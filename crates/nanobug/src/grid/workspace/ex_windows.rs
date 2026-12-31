//! Adapt modal Ex window commands to retained editors and native surfaces.

mod preview;

use super::{Workspace, editor_splits::SplitAxis};
use crate::{grid::windows::editor::EditorWindow, ui::theme::ThemeChoice};
use gpui::{Context, Window};
use nanobug::{
    commands::{CommandResult, Failure},
    i18n,
    vim::{Action, ExModeChange, ViewSize, WindowCommand, WindowOrientation},
};
pub(super) use preview::PreviewBuffer;

impl Workspace {
    /// Apply a window `command` from the active Vim editor.
    pub(super) fn window_extras(
        &mut self,
        command: WindowCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            WindowCommand::ColorScheme(name) => {
                if name.is_empty() {
                    let name = match self.appearance.theme {
                        ThemeChoice::Dark => "dark",
                        ThemeChoice::Light => "light",
                        ThemeChoice::System => "system",
                    };
                    self.show_ex_setting(name.into());
                } else {
                    let name = if name == "default" {
                        "dark".into()
                    } else {
                        name
                    };
                    self.action(Action::Appearance("theme".into(), name), window, cx);
                }
            }
            WindowCommand::Language(arguments) => self.ex_language(&arguments, window, cx),
            WindowCommand::PreviewBuffer { selector, command } => {
                self.preview_ex_buffer(&selector, command, window, cx)
            }
            WindowCommand::Redraw => self.sync(window, cx),
            WindowCommand::SyncBind => {
                self.vim_destination("workspace.sync_scroll", serde_json::json!({}), window, cx)
            }
            WindowCommand::Resize {
                window: number,
                columns,
                size,
            } => {
                let columns = self
                    .active_ex_window_modifiers
                    .orientation
                    .map_or(columns, |orientation| {
                        orientation == WindowOrientation::Vertical
                    });
                let (change, count) = match size {
                    ViewSize::Maximum => ("set", None),
                    ViewSize::Absolute(value) => ("set", Some(value)),
                    ViewSize::Relative(delta) => (
                        if delta < 0 { "shrink" } else { "grow" },
                        Some(delta.unsigned_abs()),
                    ),
                };
                let mut args = serde_json::json!({
                    "axis": if columns { "columns" } else { "rows" },
                    "target": "view",
                    "change": change,
                });
                if let Some(number) = number {
                    args["window"] = number.into();
                }
                if let Some(count) = count {
                    args["count"] = count.into();
                }
                self.vim_destination("workspace.resize", args, window, cx);
            }
            WindowCommand::Sleep {
                duration,
                hide_caret,
            } => self.sleep_editor_for(duration, hide_caret, window, cx),
            WindowCommand::ChangeMode { kind, line_end } => {
                self.change_ex_mode(kind, line_end, window, cx)
            }
            WindowCommand::Information(info) => self.show_ex_information(info, window, cx),
            WindowCommand::HelpClose if self.help.is_open() => {
                self.vim_destination("shortcuts.close", serde_json::json!({}), window, cx)
            }
            WindowCommand::HelpClose => self.vim_destination(
                "workspace.close_window",
                serde_json::json!({"target":"help"}),
                window,
                cx,
            ),
            WindowCommand::ApplyOption => {
                self.vim_destination("vim.options.apply", serde_json::json!({}), window, cx)
            }
        }
    }

    /// Show a successful Ex setting query without interrupting a sourced command sequence.
    pub(super) fn show_ex_setting(&mut self, result: String) {
        self.set_status(String::new());
        if let Some(project) = self.projects.active_project_mut() {
            project.editor.edit(|vim, _| {
                vim.message = result;
                Action::None
            });
        }
    }

    /// Update the addressed split by `size`, preserving its sibling layout and focus.
    pub(super) fn resize_editor_view(
        &mut self,
        number: Option<usize>,
        columns: bool,
        size: ViewSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let area = self.visible_editor_region();
        let project = self.projects.active_mut();
        let pane = if let Some(number) = number {
            let Some(pane) = number
                .checked_sub(1)
                .and_then(|index| project.splits().ids().get(index).copied())
            else {
                self.set_status(i18n::text("vim_bracket.no_buffer").into());
                return Err(Failure::unavailable("window_unavailable"));
            };
            pane
        } else {
            project.active_editor_id()
        };
        let rect = project
            .splits()
            .rect(pane, area)
            .ok_or_else(|| Failure::unavailable("window_unavailable"))?;
        let body = EditorWindow::body(rect);
        let axis = if columns {
            SplitAxis::Columns
        } else {
            SplitAxis::Rows
        };
        let physical = if columns { body.w } else { body.h };
        let maximum = if columns {
            area.w
        } else {
            EditorWindow::body(area).h
        };
        let current = project.editor_by_id(pane).map_or(physical, |editor| {
            if columns {
                physical
            } else {
                editor.vim().view_height(physical)
            }
        });
        let desired = match size {
            ViewSize::Maximum => maximum,
            ViewSize::Absolute(value) => value,
            ViewSize::Relative(increment) => current.saturating_add_signed(increment),
        }
        .max(1)
        .min(maximum.max(1));
        let delta = desired as isize - physical as isize;
        let window_resized = project.splits_mut().resize_pane(pane, area, axis, delta);
        if !columns {
            let limit = (!window_resized && !matches!(size, ViewSize::Maximum)).then_some(desired);
            project
                .editor_by_id_mut(pane)
                .expect("retained resize target")
                .edit(|vim, _| {
                    vim.set_ex_view_height(limit);
                    Action::None
                });
        }
        self.sync(window, cx);
        Ok(())
    }

    /// Change the active Vim or native PTY input mode.
    fn change_ex_mode(
        &mut self,
        kind: ExModeChange,
        line_end: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.projects.active_project() else {
            return;
        };
        if project.editor.terminal().is_some() {
            let id = match kind {
                ExModeChange::Insert => "terminal.input",
                ExModeChange::StopInsert => "terminal.review",
                _ => {
                    self.set_vim_result(nanobug::commands::Execution::failure(
                        Failure::unavailable("terminal_mode_unavailable"),
                    ));
                    return;
                }
            };
            self.vim_destination(id, serde_json::json!({}), window, cx);
            return;
        }
        self.run_vim(
            |vim, register| vim.apply_ex_mode(kind, line_end, register),
            window,
            cx,
        );
        self.sync(window, cx);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::grid::workspace::native_test;
    use anyhow::{Context as _, Result, ensure};
    use gpui::{AppContext, px, size};
    use nanobug::plugins::session::Options;
    use std::{fs, time::Duration};

    /// Theme and language commands change the active native appearance and save that preference.
    #[test]
    #[ignore = "requires Windows DirectWrite and DirectX"]
    fn native_ex_window_theme_and_language() -> Result<()> {
        struct RestoreLocale(i18n::Locale);

        impl Drop for RestoreLocale {
            fn drop(&mut self) {
                i18n::set_locale(self.0);
            }
        }

        let _locale = RestoreLocale(i18n::locale());
        let temporary = tempfile::tempdir()?;
        let root = temporary.path().join("project");
        fs::create_dir(&root)?;
        let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
        native_test::run_async(
            root,
            options,
            |_| {},
            async move |handle, app| {
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        let mut run = |workspace: &mut Workspace, command: &str| {
                            workspace.run_vim(
                                |vim, register| vim.execute_ex_line(command, register),
                                window,
                                cx,
                            );
                        };
                        run(workspace, "colorscheme light");
                        ensure!(workspace.appearance.theme == ThemeChoice::Light);
                        run(workspace, "colorscheme");
                        ensure!(workspace.projects.active().editor.vim().message == "light");
                        run(workspace, "colorscheme unknown");
                        ensure!(workspace.appearance.theme == ThemeChoice::Light);
                        ensure!(!workspace.projects.active().status.is_empty());
                        run(workspace, "language messages zh_CN.UTF-8");
                        ensure!(i18n::locale() == i18n::Locale::SimplifiedChinese);
                        run(workspace, "language messages");
                        ensure!(
                            workspace
                                .projects
                                .active()
                                .editor
                                .vim()
                                .message
                                .contains("zh-CN")
                        );
                        let path = workspace
                            .appearance_settings_path
                            .as_ref()
                            .context("settings path")?;
                        let settings = fs::read_to_string(path)?;
                        ensure!(settings.contains("theme = \"light\""));
                        ensure!(settings.contains("language = \"zh-CN\""));
                        Ok(())
                    })
                })?
            },
        )
    }

    /// Preview the existing buffer and retarget an options change to the source window.
    #[test]
    #[ignore = "requires Windows DirectWrite and DirectX"]
    fn native_ex_window_previews_and_applies_options_in_the_source() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let root = temporary.path().join("project");
        fs::create_dir(&root)?;
        let first = root.join("first.txt");
        let second = root.join("second.txt");
        fs::write(&first, "first\n")?;
        fs::write(&second, "second\n")?;
        let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
        native_test::run_async(
            root,
            options,
            |_| {},
            async move |handle, app| {
                app.update_window(handle.into(), |_, window, _| {
                    window.resize(size(px(1200.), px(880.)));
                })?;
                app.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        workspace.open(first.clone(), window, cx);
                        let shared = workspace.projects.active().editor.vim().doc.buffer_number();
                        workspace.open(second.clone(), window, cx);
                        workspace.sync(window, cx);
                        let source = workspace.projects.active().active_editor_id();
                        let run = |workspace: &mut Workspace,
                                   command: &str,
                                   window: &mut Window,
                                   cx: &mut Context<Workspace>| {
                            workspace.run_vim(
                                |vim, register| vim.execute_ex_line(command, register),
                                window,
                                cx,
                            );
                            workspace.sync(window, cx);
                        };
                        run(workspace, &format!("pbuffer {shared}"), window, cx);
                        let project = workspace.projects.active();
                        ensure!(project.active_editor_id() == source);
                        let preview = project
                            .preview_pane()
                            .and_then(|pane| project.editor_by_id(pane))
                            .with_context(|| {
                                let area = workspace.visible_editor_region();
                                format!(
                                    "preview pane was not created: {} ({} by {})",
                                    project.status, area.w, area.h
                                )
                            })?;
                        ensure!(preview.vim().doc.buffer_number() == shared);
                        ensure!(preview.vim().doc.text == "first\n");
                        run(workspace, "pclose", window, cx);
                        run(workspace, "options", window, cx);
                        let sheet = workspace.projects.active().active_editor_id();
                        ensure!(sheet != source);
                        ensure!(
                            workspace
                                .projects
                                .active()
                                .editor
                                .vim()
                                .doc
                                .text
                                .contains("  set tabstop=")
                        );
                        workspace.run_vim(
                            |vim, _| {
                                let offset =
                                    vim.doc.text.find("  set tabstop=").expect("tabstop row");
                                let row = vim.doc.location(offset).0;
                                let range = vim.doc.line_range(row);
                                let start = range.start;
                                vim.doc.replace(range, "  set tabstop=8", true);
                                vim.set_cursor(start);
                                Action::None
                            },
                            window,
                            cx,
                        );
                        workspace.run_vim(|vim, register| vim.key("Enter", register), window, cx);
                        let project = workspace.projects.active();
                        ensure!(project.active_editor_id() == sheet);
                        ensure!(
                            project
                                .editor_by_id(source)
                                .expect("source editor")
                                .vim()
                                .doc
                                .tabstop()
                                == 8
                        );
                        ensure!(!project.editor.vim().doc.modified());
                        Ok(())
                    })
                })?
            },
        )
    }
}
