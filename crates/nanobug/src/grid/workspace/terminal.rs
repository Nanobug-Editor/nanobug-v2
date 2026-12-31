//! Connect the retained terminal buffer to native keys, clipboard, IME and PTY events.

mod commands;
use super::{Workspace, layout::Focus, projects::SplitDocument};
use crate::grid::render::Rect;
use crate::grid::windows::{
    editor::EditorWindow,
    terminal::{KeyResult, Terminal},
};
use alacritty_terminal::event::Event;
pub(super) use commands::{default_bindings, register_commands};
use gpui::{ClipboardItem, Context, KeyDownEvent, Window};
use nanobug::{
    i18n,
    vim::{Action, EditorCommand, Mode, RegisterKind},
};
use std::path::PathBuf;
#[cfg(all(test, windows))]
mod frame_tests;

#[cfg(all(test, windows))]
mod lifecycle_tests;

#[cfg(all(test, windows))]
mod wheel_tests;

impl Workspace {
    /// Open a PTY using the active project's directory and optional `command`.
    pub(super) fn open_terminal(
        &mut self,
        command: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.projects.active_project() else {
            return;
        };
        if self.active_ex_window_modifiers.orientation.is_some()
            || self.ex_tab_insertion().is_some()
        {
            let original = project.active_editor_id();
            self.open_editor_split_at(true, false, SplitDocument::Empty, None, window, cx);
            if self.projects.active().active_editor_id() == original {
                return;
            }
        }
        let directory = self.ex_current_dir().to_owned();
        self.open_terminal_in(directory, command, window, cx);
    }

    /// Start a shell at a captured directory without changing the project's working directory.
    pub(super) fn open_terminal_in(
        &mut self,
        directory: PathBuf,
        command: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let area = EditorWindow::terminal_viewport(self.active_editor_area()).cells;
        let number = match self.start_terminal_session(directory, command, area, window, cx) {
            Ok(number) => number,
            Err(error) => {
                self.set_status(error.to_string());
                self.sync(window, cx);
                return;
            }
        };
        self.finish_editor_input(window, cx);
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let project = self.projects.active_mut();
        project.focus_pane(Focus::Editor);
        project.select_session_buffer(number, now);
        project.status.clear();
        self.last_cursor_space = None;
        self.sync(window, cx);
    }

    /// Start `command` in `directory` at the given cell size and route its output even while hidden.
    fn start_terminal_session(
        &mut self,
        directory: PathBuf,
        command: Option<String>,
        area: Rect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<u64> {
        let (terminal, events) =
            Terminal::start(directory, command, area.w, area.h).map_err(|error| {
                anyhow::anyhow!(i18n::format("terminal.failed", &[("error", &error)]))
            })?;
        let number = self.projects.active_mut().register_terminal(terminal);

        // Drain batches of output without scheduling a whole repaint for each PTY packet.
        cx.spawn_in(window, async move |workspace, cx| {
            while let Ok(first) = events.recv().await {
                let batch = std::iter::once(first)
                    .chain(std::iter::from_fn(|| events.try_recv().ok()).take(63))
                    .collect::<Vec<_>>();
                let updated = cx.update(|window, cx| {
                    workspace.update(cx, |workspace, cx| {
                        workspace.terminal_events(number, batch, window, cx)
                    })
                });
                if !matches!(updated, Ok(Ok(true))) {
                    break;
                }
            }
        })
        .detach();
        Ok(number)
    }

    /// Open or focus the project shell below all editor splits, hiding it when already focused.
    fn toggle_terminal_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.finish_editor_input(window, cx);
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let project = self.projects.active_mut();
        if !project.hide_focused_terminal_panel(now) {
            let reveal_editor = project.hidden_pane == Some(Focus::Editor);
            if reveal_editor {
                project.hidden_pane = None;
                self.update_layout(window, cx);
            }
            if let Err(error) = self.open_terminal_panel(now, window, cx) {
                if reveal_editor {
                    self.projects.active_mut().hidden_pane = Some(Focus::Editor);
                }
                self.set_status(error.to_string());
                self.sync(window, cx);
                return false;
            }
        }
        self.projects.active_mut().status.clear();
        self.reset_tab_view(window, cx);
        self.sync(window, cx);
        true
    }

    /// Measure the pane before starting a shell so its first prompt sees the actual text grid.
    fn open_terminal_panel(
        &mut self,
        now: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let area = self.visible_editor_region();
        let project = self.projects.active();
        let bounds = project
            .terminal_panel_bounds(area)
            .ok_or_else(|| anyhow::anyhow!(i18n::text("editor.split_no_space")))?;
        let retained = project.shortcut_terminal();
        let number = match retained {
            Some(number) => number,
            None => self.start_terminal_session(
                project.root.clone(),
                None,
                EditorWindow::terminal_viewport(bounds).cells,
                window,
                cx,
            )?,
        };
        let project = self.projects.active_mut();
        let result = project.show_terminal_panel(number, area, bounds.h, now);
        if !matches!(result, Ok(true)) && retained.is_none() {
            project.remove_session_buffer(number, now);
        }
        anyhow::ensure!(result?, "{}", i18n::text("editor.split_no_space"));
        Ok(())
    }

    /// Deliver PTY `events` to Session buffer `number`, including while every view is hidden.
    fn terminal_events(
        &mut self,
        number: u64,
        events: Vec<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let visible = self.projects.active_project().is_some_and(|project| {
            project
                .page_editors()
                .any(|(_, editor)| editor.vim().doc.buffer_number() == number)
        });
        let terminal = self
            .projects
            .ordered()
            .find_map(|project| project.terminal(number));
        if let Some(terminal) = terminal {
            for event in events {
                terminal.event(event);
            }
            let running = !terminal.exited();
            if visible {
                self.terminal_frame_pending = true;
                self.schedule_scroll(window, cx);
            }
            running
        } else {
            false
        }
    }

    /// Return the terminal when the active editor, rather than a popup or Ex prompt, owns keys.
    pub(super) fn terminal_keys_active(&self) -> bool {
        !self.modal_open()
            && !self.builtin_native_open()
            && self.projects.active_project().is_some_and(|project| {
                project.focus == Focus::Editor
                    && project.editor.terminal().is_some()
                    && !project.editor.vim().accepts_text()
            })
    }

    /// Return the focused editor while its terminal accepts live input.
    pub(super) fn terminal_input_editor(&self) -> Option<&EditorWindow> {
        if !self.terminal_keys_active() {
            return None;
        }
        let editor = &self.projects.active().editor;
        editor.terminal()?.accepts_text().then_some(editor)
    }

    /// Resume this editor's child input after its single temporary Normal command.
    pub(super) fn finish_terminal_normal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal_keys_active()
            && self
                .projects
                .active_mut()
                .editor
                .terminal_mut()
                .is_some_and(Terminal::finish_normal)
        {
            self.sync(window, cx);
        }
    }

    /// Send native input or paste to the active PTY, leaving the source file stationary.
    pub(super) fn commit_terminal_text(&mut self, text: &str, pasted: bool) {
        if self.terminal_input_editor().is_some()
            && let Some(terminal) = self.projects.active_mut().editor.terminal_mut()
        {
            terminal.commit(text, pasted);
        }
    }

    /// Use the standard Vim prompt, history and motion rules to search the focused terminal.
    fn search_terminal(
        &mut self,
        command: EditorCommand,
        line_only: bool,
        count: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.projects
            .active_mut()
            .editor
            .prepare_terminal_search(line_only);
        self.run_vim(
            |vim, register| {
                vim.execute_counted_command(command, count, register, &mut |_, _, _, _| None)
            },
            window,
            cx,
        );
        self.finish_terminal_normal(window, cx);
    }

    /// Make a terminal yank available to ordinary Vim puts and native clipboard pastes.
    fn copy_terminal_selection(
        &mut self,
        text: String,
        kind: RegisterKind,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        self.projects.active_mut().editor.edit(|_, register| {
            register.yank(text, kind);
            Action::None
        });
    }

    /// Intercept a terminal's `event`, retaining native text handling when requested by the PTY.
    pub(super) fn terminal_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        if !self.terminal_keys_active() {
            return None;
        }
        let project = self.projects.active_mut();
        match project.editor.terminal_mut()?.raw_key(&event.keystroke) {
            KeyResult::Text => return Some(false),
            KeyResult::Consume => {}
            KeyResult::Copy(..) => unreachable!("raw terminal input cannot copy"),
        }
        self.sync(window, cx);
        Some(true)
    }
}

#[cfg(all(test, windows))]
pub(super) use tests::approve_program;

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::grid::workspace::native_test;
    use anyhow::{Context as _, Result, ensure};
    use gpui::{AppContext, EntityInputHandler, Keystroke, MouseButton, MouseDownEvent};
    use nanobug::plugins::session::Options;
    use std::{
        fs,
        time::{Duration, Instant},
    };

    /// Send one physical `key` through the actual native dispatcher for `window`.
    pub(super) fn press(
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

    pub(in crate::grid::workspace) fn approve_program(
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Result<()> {
        ensure!(workspace.command_prompt.is_some());
        press(workspace, "y", window, cx)?;
        ensure!(workspace.command_prompt.is_none());
        Ok(())
    }

    /// Submit an Ex `command` through native input in the focused pane.
    pub(super) fn ex(
        workspace: &mut Workspace,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Result<()> {
        press(workspace, ":", window, cx)?;
        ensure!(
            workspace.projects.active().editor.vim().mode == Mode::Command,
            "did not enter the Ex prompt for {command}"
        );
        workspace.replace_text_in_range(None, command, window, cx);
        press(workspace, "enter", window, cx)
    }

    /// Ctrl+/ shares the full editor width and resumes the same shell after hiding its pane.
    #[test]
    #[ignore = "requires Windows DirectWrite and ConPTY"]
    fn native_ctrl_slash_terminal_below_editor_group() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let root = temporary.path().join("project");
        fs::create_dir(&root)?;
        fs::write(root.join("README.md"), "first file\n")?;
        fs::write(root.join("notes.txt"), "second file\n")?;
        let reported_size = root.join("terminal-size.txt");
        let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
        native_test::run_async(
            root,
            options,
            |workspace| workspace.projects.active_mut().focus_pane(Focus::Editor),
            async move |handle, app| {
                app.update_window(handle.into(), |_, window, _| {
                    window.resize(gpui::size(gpui::px(960.), gpui::px(800.)));
                })?;
                app.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                let (buffer, other, columns) =
                    app.update(|app| {
                        handle.update(app, |workspace, window, cx| -> Result<_> {
                        workspace.sync(window, cx);
                        ex(workspace, "vsplit notes.txt", window, cx)?;
                        let original = workspace.editor_rects();
                        ensure!(original.len() == 2);
                        let explorer = workspace.layout.tree;
                        let source = workspace.projects.active().active_editor_id();
                        let editor = workspace.visible_editor_region();

                        press(workspace, "ctrl-/", window, cx)?;
                        let project = workspace.projects.active();
                        ensure!(
                            project.editor.terminal().is_some(),
                            "Ctrl+/ should open a terminal"
                        );
                        ensure!(
                            workspace.accepts_native_text(),
                            "typing should reach the shell"
                        );
                        let buffer = project.editor.vim().doc.buffer_number();
                        let bottom = workspace.active_editor_area();
                        ensure!(bottom.x == editor.x && bottom.w == editor.w);
                        ensure!(bottom.y + bottom.h == editor.y + editor.h);
                        let body = EditorWindow::body(bottom);
                        let text = project.editor.text_area(bottom);
                        ensure!(text.w + 1 == body.w, "both margins together use one column");
                        let mut cropped = workspace.layout;
                        cropped.visible_cols = body.x + 5;
                        ensure!(
                            cropped.visible_region(text).w == 4,
                            "the PTY only counts whole visible columns"
                        );
                        let [_, layer] = project.editor.content_layers(
                            bottom,
                            workspace.metrics,
                            &workspace.editor_panels.numbers,
                            &workspace.editor_panels.text,
                        );
                        let clip = layer.clip.context("terminal text clip")?;
                        let interior = body.pixels(workspace.metrics);
                        for gap in [
                            clip.left() - interior.left(),
                            interior.right() - clip.right(),
                        ] {
                            ensure!(
                                (f32::from(gap) / workspace.metrics.cw - 0.5).abs() < 0.001,
                                "each side of the terminal text needs half a cell of padding"
                            );
                        }
                        let rows = body.h;
                        ensure!(
                            rows == (EditorWindow::body(editor).h / 3).clamp(4, 12),
                            "initial terminal height should follow the available rows, got {rows}"
                        );
                        ensure!(workspace.layout.tree == explorer && explorer.h > bottom.h);
                        let rects = workspace.editor_rects();
                        ensure!(rects.len() == 3);
                        for (id, before) in &original {
                            let (_, after) = rects
                                .iter()
                                .find(|(pane, _)| pane == id)
                                .context("file pane")?;
                            ensure!(after.x == before.x && after.w == before.w);
                            ensure!(after.y + after.h == bottom.y);
                        }

                        let mut restored =
                            crate::grid::workspace::projects::WorkspaceTabs::new(Vec::new());
                        restored.restore_ex_session(&project.ex_session_snapshot()?)?;
                        ensure!(restored.active().split_count() == 2);
                        ensure!(restored.active().active_editor_id() == source);
                        let other = original
                            .iter()
                            .find(|(id, _)| *id != source)
                            .context("other file")?
                            .0;
                        press(workspace, "escape", window, cx)?;
                        ex(workspace, "resize 1", window, cx)?;
                        ensure!(EditorWindow::body(workspace.active_editor_area()).h == 2);
                        press(workspace, "ctrl-/", window, cx)?;
                        let mut restored =
                            crate::grid::workspace::projects::WorkspaceTabs::new(Vec::new());
                        restored.restore_ex_session(
                            &workspace.projects.active().ex_session_snapshot()?,
                        )?;
                        let compact = Rect { h: 8, ..editor };
                        let bounds = restored.active().terminal_panel_bounds(compact)
                            .context("small remembered terminal fits below the editors")?;
                        ensure!(EditorWindow::body(bounds).h == 2);
                        press(workspace, "ctrl-/", window, cx)?;
                        ensure!(EditorWindow::body(workspace.active_editor_area()).h == 2);
                        press(workspace, "escape", window, cx)?;
                        ex(workspace, "resize 99", window, cx)?;
                        ensure!(EditorWindow::body(workspace.active_editor_area()).h > 12);
                        ex(workspace, "resize 3", window, cx)?;
                        ensure!(EditorWindow::body(workspace.active_editor_area()).h == 3);
                        let edge = workspace.active_editor_area();
                        let divider = workspace
                            .projects
                            .active()
                            .splits()
                            .divider_at(
                                editor,
                                crate::grid::workspace::editor_splits::SplitAxis::Rows,
                                edge.x,
                                edge.y,
                            )
                            .context("terminal divider")?;
                        ensure!(workspace.move_editor_divider(divider, edge.x, edge.y - 13));
                        workspace.sync(window, cx);
                        ensure!(EditorWindow::body(workspace.active_editor_area()).h == 16);
                        press(workspace, "i", window, cx)?;
                        let report_size = concat!(
                            "powershell.exe -NoProfile -Command \"",
                            "[Console]::Write(('terminal output' + [Environment]::NewLine) * 30); ",
                            "[IO.File]::WriteAllText('terminal-size.txt',",
                            "('{0}x{1}' -f [Console]::WindowWidth, [Console]::WindowHeight))\"",
                        );
                        workspace.replace_text_in_range(None, report_size, window, cx);
                        press(workspace, "enter", window, cx)?;
                        workspace.replace_and_mark_text_in_range(
                            None,
                            "zhong",
                            Some(5..5),
                            window,
                            cx,
                        );
                        ensure!(workspace.marked_text_range(window, cx) == Some(0..5));
                        press(workspace, "ctrl-/", window, cx)?;
                        ensure!(
                            workspace.editor_rects() == original
                                && workspace.layout.tree == explorer
                        );
                        let project = workspace.projects.active();
                        ensure!(project.active_editor_id() == source);
                        ensure!(project.terminal(buffer).is_some_and(|term| !term.exited()));
                        ensure!(!workspace.accepts_text_input(window, cx));
                        ensure!(workspace.marked_text_range(window, cx).is_none());
                        Ok((buffer, other, text.w))
                    })
                    })??;

                let deadline = Instant::now() + Duration::from_secs(10);
                loop {
                    if let Ok(size) = fs::read_to_string(&reported_size)
                        && !size.is_empty()
                    {
                        ensure!(
                            size == format!("{columns}x16"),
                            "the Windows console reported {size}"
                        );
                        let scrolled = app.update(|app| {
                            handle.update(app, |workspace, _, _| {
                                workspace
                                    .projects
                                    .active()
                                    .terminal(buffer)
                                    .is_some_and(|term| term.line_count() >= 30)
                            })
                        })?;
                        if scrolled {
                            break;
                        }
                    }
                    ensure!(
                        Instant::now() < deadline,
                        "the hidden shell did not report its height and produce scrollback"
                    );
                    app.background_executor()
                        .timer(Duration::from_millis(25))
                        .await;
                }

                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        press(workspace, "ctrl-/", window, cx)?;
                        ensure!(
                            workspace.projects.active().editor.vim().doc.buffer_number() == buffer
                        );
                        ensure!(EditorWindow::body(workspace.active_editor_area()).h == 16);
                        ensure!(workspace.accepts_text_input(window, cx));
                        let panel = workspace.projects.active().active_editor_id();
                        ensure!(workspace.focus_editor_pane(other, window, cx));
                        press(workspace, "ctrl-/", window, cx)?;
                        ensure!(workspace.projects.active().active_editor_id() == panel);
                        ensure!(workspace.editor_rects().len() == 3);
                        press(workspace, "ctrl-/", window, cx)?;
                        ensure!(workspace.projects.active().active_editor_id() == other);
                        workspace.projects.active_mut().focus_pane(Focus::Manager);
                        press(workspace, "ctrl-/", window, cx)?;
                        ensure!(
                            workspace.projects.active().editor.vim().doc.buffer_number() == buffer
                        );
                        press(workspace, "ctrl-/", window, cx)?;
                        ensure!(workspace.projects.active().focus == Focus::Manager);

                        let area = workspace.visible_editor_region();
                        let mut restored =
                            crate::grid::workspace::projects::WorkspaceTabs::new(Vec::new());
                        restored.restore_ex_session(
                            &workspace.projects.active().ex_session_snapshot()?,
                        )?;
                        let bounds = restored
                            .active()
                            .terminal_panel_bounds(area)
                            .context("restored panel height")?;
                        ensure!(EditorWindow::body(bounds).h == 16);
                        press(workspace, "ctrl-/", window, cx)?;
                        press(workspace, "escape", window, cx)?;
                        ex(workspace, "close", window, cx)?;
                        ensure!(workspace.editor_rects().len() == 2);
                        press(workspace, "ctrl-/", window, cx)?;
                        ensure!(EditorWindow::body(workspace.active_editor_area()).h == 16);
                        Ok(())
                    })
                })??;
                Ok(())
            },
        )
    }

    /// Route workspace navigation from both input and review in a real bottom terminal.
    #[test]
    #[ignore = "requires Windows DirectWrite and ConPTY"]
    fn native_terminal_honors_workspace_shortcuts() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let root = temporary.path().join("project");
        fs::create_dir(&root)?;
        fs::write(root.join("README.md"), "editor pane\n")?;
        let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
        native_test::run_async(
            root,
            options,
            |workspace| workspace.projects.active_mut().focus_pane(Focus::Editor),
            async move |handle, app| {
                app.update_window(handle.into(), |_, window, _| {
                    window.resize(gpui::size(gpui::px(960.), gpui::px(800.)));
                })?;
                app.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                app.update(|app| handle.update(app, check_terminal_workspace_shortcuts))?
            },
        )
    }

    /// Exercise the real dispatcher with a bottom terminal, then with the same buffer in a split.
    fn check_terminal_workspace_shortcuts(
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Result<()> {
        workspace.sync(window, cx);
        let file = workspace.projects.active().active_editor_id();
        press(workspace, "ctrl-/", window, cx)?;
        let terminal = workspace.projects.active().active_editor_id();
        ensure!(
            file != terminal && workspace.accepts_native_text(),
            "open bottom terminal in input mode: {}",
            workspace.projects.active().status
        );
        let number = workspace.projects.active().editor.vim().doc.buffer_number();
        for key in ["space", "\\", "ctrl-j", "ctrl-l"] {
            press(workspace, key, window, cx)?;
            ensure!(
                workspace.keymap.resolver.prefix().is_none()
                    && workspace.accepts_native_text()
                    && workspace.projects.active().active_editor_id() == terminal,
                "{key} at the bottom-right edge"
            );
        }
        let height = EditorWindow::body(workspace.active_editor_area()).h;
        press(workspace, "ctrl-down", window, cx)?;
        ensure!(EditorWindow::body(workspace.active_editor_area()).h == height - 2);
        press(workspace, "ctrl-up", window, cx)?;
        ensure!(
            EditorWindow::body(workspace.active_editor_area()).h == height
                && workspace.accepts_native_text()
        );

        let root = workspace.projects.active().root.clone();
        let visible = |ws: &Workspace, path: &std::path::Path| {
            ws.projects
                .active()
                .manager
                .as_ref()
                .unwrap()
                .tree()
                .entries
                .iter()
                .any(|entry| entry.path == path)
        };
        let first = root.join("refresh.txt");
        fs::write(&first, "new")?;
        ensure!(!visible(workspace, &first));
        press(workspace, "f5", window, cx)?;
        ensure!(visible(workspace, &first) && workspace.accepts_native_text());
        ensure!(
            workspace
                .notifications
                .latest()
                .is_some_and(|toast| toast.matches_message(
                    crate::grid::render::MessageLevel::Info,
                    i18n::text("workspace.project_refreshed")
                ))
        );
        let initial = workspace.cursor.read(cx).effect();
        for key in ["f6", "shift-f6"] {
            press(workspace, key, window, cx)?;
            let effect = workspace.cursor.read(cx).effect();
            ensure!((effect == initial) == (key == "shift-f6") && workspace.accepts_native_text());
            native_test::check_cursor_notice(workspace, effect)?;
        }
        press(workspace, "f7", window, cx)?;
        ensure!(
            workspace
                .notifications
                .latest()
                .is_some_and(|toast| toast.matches_message(
                    crate::grid::render::MessageLevel::Info,
                    i18n::text("cursor.config_reloaded")
                ))
        );
        for keys in [&["f5"][..], &["space", "escape"][..]] {
            press(workspace, "ctrl-\\", window, cx)?;
            press(workspace, "ctrl-o", window, cx)?;
            ensure!(!workspace.accepts_native_text());
            for key in keys {
                press(workspace, key, window, cx)?;
            }
            ensure!(
                workspace.accepts_native_text(),
                "resume terminal input after one workspace command {keys:?}"
            );
        }
        for binding in [
            serde_json::json!({"keys":"F5","focus":"terminal","unbind":true}),
            serde_json::json!({"keys":"F12","focus":"terminal","command":"explorer.refresh"}),
        ] {
            workspace
                .execute_command(
                    "keymap.edit",
                    serde_json::json!({"scope":"session","binding":binding}),
                    nanobug::commands::Call::user(nanobug::commands::Source::Palette),
                    window,
                    cx,
                )
                .into_ready()
                .unwrap()?;
        }
        let second = root.join("rebound.txt");
        fs::write(&second, "new")?;
        press(workspace, "f5", window, cx)?;
        ensure!(!visible(workspace, &second));
        press(workspace, "f12", window, cx)?;
        ensure!(visible(workspace, &second) && workspace.accepts_native_text());
        workspace.replace_and_mark_text_in_range(None, "zhong", Some(5..5), window, cx);
        press(workspace, "ctrl-k", window, cx)?;
        ensure!(
            workspace.projects.active().active_editor_id() == file,
            "Ctrl+k from the terminal input must focus the editor above"
        );
        ensure!(workspace.marked_text_range(window, cx).is_none());
        press(workspace, "ctrl-j", window, cx)?;
        ensure!(workspace.projects.active().active_editor_id() == terminal);
        press(workspace, "escape", window, cx)?;
        press(workspace, "ctrl-h", window, cx)?;
        ensure!(workspace.projects.active().focus == Focus::Manager);
        press(workspace, "ctrl-l", window, cx)?;
        ensure!(
            workspace.projects.active().focus == Focus::Editor
                && workspace.projects.active().active_editor_id() == terminal
        );

        press(workspace, "ctrl-k", window, cx)?;
        ex(workspace, "rightbelow vsplit", window, cx)?;
        let right = workspace.projects.active().active_editor_id();
        press(workspace, "ctrl-h", window, cx)?;
        ensure!(workspace.projects.active().active_editor_id() == file);
        ex(workspace, &format!("buffer {number}"), window, cx)?;
        ensure!(workspace.projects.active().editor.terminal().is_some());
        for (key, destination) in [("ctrl-l", right), ("ctrl-j", terminal)] {
            press(workspace, "i", window, cx)?;
            press(workspace, key, window, cx)?;
            ensure!(
                workspace.projects.active().active_editor_id() == destination,
                "{key} from a terminal split"
            );
            ensure!(workspace.focus_editor_pane(file, window, cx));
        }

        press(workspace, "escape", window, cx)?;
        press(workspace, "space", window, cx)?;
        press(workspace, "?", window, cx)?;
        ensure!(
            workspace.help.is_open(),
            "terminal Normal mode uses the workspace leader"
        );
        press(workspace, "escape", window, cx)?;
        ensure!(workspace.help.is_open(), "Escape keeps shortcut help open");
        press(workspace, "q", window, cx)?;
        ensure!(!workspace.help.is_open(), "q closes shortcut help");
        for key in ["space", "p", "a"] {
            press(workspace, key, window, cx)?;
        }
        ensure!(workspace.projects.start().is_some() && workspace.projects.len() == 2);
        press(workspace, "alt-k", window, cx)?;
        ensure!(workspace.projects.active().editor.terminal().is_some());
        press(workspace, "i", window, cx)?;
        press(workspace, "alt-l", window, cx)?;
        ensure!(
            workspace.projects.start().is_some(),
            "Alt+l must switch tabs from terminal input"
        );
        press(workspace, "alt-k", window, cx)?;
        press(workspace, "ctrl-alt-end", window, cx)?;
        ensure!(
            workspace.projects.selected == 1
                && workspace.projects.active().editor.terminal().is_some()
        );
        press(workspace, "ctrl-alt-h", window, cx)?;
        ensure!(workspace.projects.selected == 0);

        press(workspace, "escape", window, cx)?;
        ex(workspace, "tnoremap xx <Esc>", window, cx)?;
        press(workspace, "i", window, cx)?;
        workspace.replace_text_in_range(None, "x", window, cx);
        ensure!(workspace.mapping_timer.is_none());
        press(workspace, "ctrl-l", window, cx)?;
        ensure!(
            workspace.projects.active().active_editor_id() == right,
            "terminal text must release the workspace shortcut"
        );
        press(workspace, "ctrl-h", window, cx)?;
        ex(workspace, "tnoremap <C-l>z <Esc>", window, cx)?;
        press(workspace, "i", window, cx)?;
        press(workspace, "ctrl-l", window, cx)?;
        ensure!(
            workspace.projects.active().active_editor_id() == right,
            "obsolete terminal maps must not intercept a workspace chord"
        );
        Ok(())
    }

    /// Retired terminal maps cannot turn PTY input into Ex commands.
    #[test]
    #[ignore = "requires Windows DirectWrite and ConPTY"]
    fn native_terminal_ignores_old_maps_and_keeps_text_in_the_pty() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let project = temporary.path().join("project");
        fs::create_dir(&project)?;
        fs::write(project.join("README.md"), "base\n")?;
        let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
        native_test::run_async(
            project,
            options,
            |_| {},
            async move |handle, app| {
                native_test::prepare_project_layout(handle, app).await?;
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        ex(workspace, "tmap <F8> <Cmd>set ignorecase<CR>", window, cx)?;
                        ex(workspace, r"tnoremap jj <C-\><C-n>", window, cx)?;
                        ex(workspace, "terminal pause", window, cx)?;
                        approve_program(workspace, window, cx)?;
                        ensure!(
                            workspace.terminal_input_editor().is_some(),
                            "Terminal input before mapping"
                        );
                        press(workspace, "f8", window, cx)?;
                        ensure!(!workspace.input_mappings.options().ignorecase);
                        workspace.replace_text_in_range(None, "j", window, cx);
                        ensure!(workspace.mapping_timer.is_none());
                        workspace.replace_text_in_range(None, "j中文", window, cx);
                        ensure!(workspace.terminal_input_editor().is_some());
                        Ok(())
                    })
                })?
            },
        )
    }

    /// Keep one running ConPTY through closing all views, preview it and protect its deletion.
    #[test]
    #[ignore = "requires the Windows DirectWrite and DirectX renderer and ConPTY"]
    fn native_shared_terminal_survives_hidden_views_and_preview() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        fs::create_dir(&project)?;
        fs::write(project.join("README.txt"), "keep the editor layout\n")?;
        let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
        native_test::run_async(
            project,
            options,
            |workspace| workspace.projects.active_mut().focus_pane(Focus::Editor),
            async move |handle, app| {
                let _keep_temp = temp;
                app.update_window(handle.into(), |_, window, _| {
                    window.resize(gpui::size(gpui::px(920.), gpui::px(580.)));
                })?;
                app.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                let number = app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<u64> {
                        workspace.sync(window, cx);
                        let source = workspace.projects.active().active_editor_id();
                        ex(workspace, "vsplit", window, cx)?;
                        ex(
                            workspace,
                            "terminal echo SHARED_READY & set /p T= & echo SHARED_DONE & set /p T=",
                            window,
                            cx,
                        )?;
                        approve_program(workspace, window, cx)?;
                        let project = workspace.projects.active();
                        let original = project.active_editor_id();
                        let number = project.editor.vim().doc.buffer_number();
                        ensure!(original != source && project.terminal(number).is_some());
                        press(workspace, "escape", window, cx)?;
                        ex(workspace, &format!("sbuffer {number}"), window, cx)?;
                        let project = workspace.projects.active();
                        let mirror = project.active_editor_id();
                        ensure!(
                            mirror != source && mirror != original && project.split_count() == 3
                        );
                        ensure!(project.editor.vim().doc.buffer_number() == number);
                        ensure!(project.editor.terminal().is_some());
                        press(workspace, "escape", window, cx)?;
                        let now = workspace.scroll_epoch.elapsed().as_secs_f64();
                        workspace
                            .projects
                            .active_mut()
                            .focus_editor_by_id(original, now);
                        ex(workspace, "close", window, cx)?;
                        ensure!(workspace.projects.active().editor_by_id(original).is_none());
                        workspace
                            .projects
                            .active_mut()
                            .focus_editor_by_id(mirror, now);
                        ex(workspace, "close", window, cx)?;
                        let project = workspace.projects.active();
                        ensure!(project.active_editor_id() == source && project.split_count() == 1);
                        ensure!(
                            project
                                .terminal(number)
                                .is_some_and(|terminal| !terminal.exited())
                        );
                        ensure!(project.session_buffer_numbers().contains(&number));
                        ensure!(
                            project
                                .editors()
                                .all(|(_, editor)| editor.terminal().is_none())
                        );
                        Ok(number)
                    })
                })??;
                let deadline = Instant::now() + Duration::from_secs(8);
                loop {
                    if app.update(|app| {
                        handle.update(app, |workspace, _, _| {
                            workspace
                                .projects
                                .active()
                                .terminal(number)
                                .is_some_and(|terminal| terminal.contains_text("SHARED_READY"))
                        })
                    })? {
                        break;
                    }
                    ensure!(
                        Instant::now() < deadline,
                        "hidden terminal did not receive output"
                    );
                    app.background_executor()
                        .timer(Duration::from_millis(20))
                        .await;
                }
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        ex(workspace, "tabnew", window, cx)?;
                        let project = workspace.projects.active();
                        let source = project.active_editor_id();
                        ensure!(project.page_count() == 2);
                        ex(workspace, &format!("pbuffer {number}"), window, cx)?;
                        let project = workspace.projects.active();
                        ensure!(project.active_editor_id() == source && project.split_count() == 2);
                        let (preview, view) = project
                            .page_editors()
                            .find(|(_, editor)| editor.vim().doc.buffer_number() == number)
                            .context("missing terminal preview")?;
                        ensure!(
                            view.terminal()
                                .is_some_and(|terminal| terminal.contains_text("SHARED_READY"))
                        );
                        let now = workspace.scroll_epoch.elapsed().as_secs_f64();
                        workspace
                            .projects
                            .active_mut()
                            .focus_editor_by_id(preview, now);
                        ensure!(workspace.accepts_text_input(window, cx));
                        workspace.replace_text_in_range(None, "preview input", window, cx);
                        press(workspace, "enter", window, cx)?;
                        press(workspace, "ctrl-\\", window, cx)?;
                        press(workspace, "ctrl-n", window, cx)?;
                        ex(workspace, &format!("bdelete {number}"), window, cx)?;
                        let project = workspace.projects.active();
                        ensure!(
                            project
                                .terminal(number)
                                .is_some_and(|terminal| !terminal.exited())
                        );
                        ensure!(
                            project.status.contains(&format!("bdelete! {number}")),
                            "{}",
                            project.status
                        );
                        Ok(())
                    })
                })??;
                let deadline = Instant::now() + Duration::from_secs(8);
                loop {
                    if app.update(|app| {
                        handle.update(app, |workspace, _, _| {
                            workspace
                                .projects
                                .active()
                                .terminal(number)
                                .is_some_and(|terminal| terminal.contains_text("SHARED_DONE"))
                        })
                    })? {
                        break;
                    }
                    ensure!(
                        Instant::now() < deadline,
                        "preview input did not reach the retained ConPTY"
                    );
                    app.background_executor()
                        .timer(Duration::from_millis(20))
                        .await;
                }
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        ex(workspace, &format!("bdelete! {number}"), window, cx)?;
                        let project = workspace.projects.active();
                        ensure!(
                            project.terminal(number).is_none()
                                && project.session_buffer(number).is_none()
                        );
                        ensure!(project.split_count() == 2 && project.page_count() == 2);
                        Ok(())
                    })
                })??;
                Ok(())
            },
        )
    }

    /// Use a real ConPTY shell and verify command entry, mode escapes, window focus and native preedit.
    #[test]
    #[ignore = "requires the Windows DirectWrite and DirectX renderer and ConPTY"]
    fn native_terminal_modes_route_conpty_and_vim_keys() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        fs::create_dir(&project)?;
        fs::write(project.join("README.txt"), "retained source\n")?;
        let script = project.join("terminal-history.cmd");
        fs::write(
            &script,
            concat!(
                "@echo off\r\nfor /L %%i in (1,1,50) do echo HISTORY%%i\r\n",
                "set /p T=NANO_READY\r\necho NANO_DONE\r\npause\r\n",
            ),
        )?;
        let options = Options::take(
            &mut vec![
                "--no-plugins".into(),
                "--plugin-profile".into(),
                temp.path().join("profile").into_os_string(),
            ],
            temp.path(),
        )?;
        native_test::run_async(
            project,
            options,
            |workspace| workspace.projects.active_mut().focus_pane(Focus::Editor),
            async move |handle, app| {
                let _keep_temp = temp;
                app.update_window(handle.into(), |_, window, _| {
                    window.resize(gpui::size(gpui::px(920.), gpui::px(580.)));
                })?;
                app.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        workspace.sync(window, cx);
                        press(workspace, "ctrl-w", window, cx)?;
                        press(workspace, "v", window, cx)?;
                        ensure!(workspace.projects.active().split_count() == 2);
                        press(workspace, ":", window, cx)?;
                        workspace.replace_text_in_range(
                            None,
                            &format!("terminal \"{}\"", script.display()),
                            window,
                            cx,
                        );
                        press(workspace, "enter", window, cx)?;
                        approve_program(workspace, window, cx)?;
                        ensure!(
                            workspace.projects.active().editor.terminal().is_some(),
                            "{:?}",
                            workspace.projects.active().status
                        );
                        ensure!(
                            workspace.accepts_text_input(window, cx),
                            "a new :terminal must accept input"
                        );
                        ensure!(
                            workspace.caret().3,
                            "a live terminal uses the insertion beam"
                        );
                        workspace.replace_and_mark_text_in_range(
                            None,
                            "zhong",
                            Some(5..5),
                            window,
                            cx,
                        );
                        press(workspace, "escape", window, cx)?;
                        ensure!(!workspace.accepts_text_input(window, cx));
                        ensure!(
                            !workspace.caret().3
                                && workspace.marked_text_range(window, cx).is_none()
                        );
                        Ok(())
                    })
                })??;
                for marker in ["NANO_READY", "NANO_DONE"] {
                    let deadline = Instant::now() + Duration::from_secs(8);
                    loop {
                        let ready = app.update(|app| {
                            handle.update(app, |workspace, _, _| {
                                workspace
                                    .projects
                                    .active()
                                    .editor
                                    .terminal()
                                    .is_some_and(|terminal| terminal.contains_text(marker))
                            })
                        })?;
                        if ready {
                            break;
                        }
                        ensure!(Instant::now() < deadline, "ConPTY output missing {marker}");
                        app.background_executor()
                            .timer(Duration::from_millis(20))
                            .await;
                    }
                    if marker == "NANO_DONE" {
                        break;
                    }
                    app.update(|app| {
                        handle.update(app, |workspace, window, cx| -> Result<()> {
                            let pane = workspace.projects.active().active_editor_id();
                            press(workspace, "i", window, cx)?;
                            let area = workspace.active_editor_area();
                            let body = EditorWindow::body(area);
                            let start = body.x as f32 + 0.5;
                            let (_, y, ..) = workspace.caret();
                            let after_prompt = start + marker.len() as f32;
                            let anchor = workspace
                                .bounds_for_range(0..0, gpui::Bounds::default(), window, cx)
                                .context("terminal input method anchor")?;
                            ensure!(
                                anchor.origin == workspace.metrics.at(after_prompt, y),
                                "the input anchor follows the padded prompt"
                            );
                            // Select the fourth character of the prompt after clicking each margin.
                            for (column, margin) in [
                                (start - 0.25, true),
                                ((body.x + body.w) as f32 - 0.25, true),
                                (start + 3.75, false),
                            ] {
                                let position = workspace.metrics.at(column, y + 0.5);
                                workspace.mouse_down(
                                    &MouseDownEvent {
                                        position,
                                        button: MouseButton::Left,
                                        click_count: 1,
                                        ..Default::default()
                                    },
                                    window,
                                    cx,
                                );
                                ensure!(
                                    workspace.accepts_native_text() == margin,
                                    "click in terminal column {column}"
                                );
                            }
                            press(workspace, "y", window, cx)?;
                            press(workspace, "shift-4", window, cx)?;
                            let copied = &workspace.projects.active().editor.register().text;
                            ensure!(
                                copied == "O_READY",
                                "clicking NANO_READY at column four copied {copied:?}"
                            );
                            for stroke in ["0", "2", "f"] {
                                press(workspace, stroke, window, cx)?;
                            }
                            workspace.replace_text_in_range(None, "A", window, cx);
                            press(workspace, "y", window, cx)?;
                            press(workspace, "shift-4", window, cx)?;
                            ensure!(
                                workspace.projects.active().editor.register().text == "ADY",
                                "a counted find should land on the second A of NANO_READY"
                            );
                            press(workspace, "g", window, cx)?;
                            press(workspace, "g", window, cx)?;
                            press(workspace, "/", window, cx)?;
                            ensure!(
                                workspace.projects.active().editor.vim().mode == Mode::Search,
                                "slash should open the regular search prompt for terminal output"
                            );
                            workspace.replace_text_in_range(None, "^HISTORY4[01]$", window, cx);
                            press(workspace, "enter", window, cx)?;
                            for (repeat, expected) in [
                                (None, "HISTORY40"),
                                (Some("n"), "HISTORY41"),
                                (Some("shift-n"), "HISTORY40"),
                            ] {
                                if let Some(key) = repeat {
                                    press(workspace, key, window, cx)?;
                                }
                                press(workspace, "y", window, cx)?;
                                press(workspace, "shift-4", window, cx)?;
                                let register = workspace.projects.active().editor.register();
                                ensure!(
                                    register.text == expected,
                                    "search {repeat:?} should yank {expected}, found {:?}",
                                    register.text
                                );
                            }
                            press(workspace, "f", window, cx)?;
                            workspace.replace_text_in_range(None, "R", window, cx);
                            press(workspace, "y", window, cx)?;
                            press(workspace, "shift-4", window, cx)?;
                            ensure!(workspace.projects.active().editor.register().text == "RY40");
                            ensure!(
                                cx.read_from_clipboard()
                                    .and_then(|item| item.text())
                                    .as_deref()
                                    == Some("RY40"),
                                "terminal yank did not publish the selected text"
                            );
                            press(workspace, "i", window, cx)?;
                            ensure!(workspace.accepts_text_input(window, cx));
                            press(workspace, "ctrl-\\", window, cx)?;
                            let hint = workspace
                                .registered_hint()
                                .context("terminal escape hint")?;
                            ensure!(hint.rows.iter().any(|row| row.label == "Ctrl+O"
                                && row.name == i18n::text("terminal.once_key")));
                            press(workspace, "ctrl-n", window, cx)?;
                            ensure!(!workspace.accepts_text_input(window, cx));
                            press(workspace, "ctrl-w", window, cx)?;
                            press(workspace, "w", window, cx)?;
                            ensure!(workspace.projects.active().active_editor_id() != pane);
                            press(workspace, "ctrl-w", window, cx)?;
                            press(workspace, "p", window, cx)?;
                            ensure!(workspace.projects.active().active_editor_id() == pane);
                            press(workspace, "a", window, cx)?;
                            press(workspace, "ctrl-\\", window, cx)?;
                            press(workspace, "ctrl-o", window, cx)?;
                            press(workspace, "g", window, cx)?;
                            ensure!(!workspace.accepts_text_input(window, cx));
                            press(workspace, "g", window, cx)?;
                            ensure!(workspace.accepts_text_input(window, cx));
                            // The PTY remains the only text owner when the project disables Vim.
                            workspace
                                .execute_command(
                                    "keymap.set_vim",
                                    serde_json::json!({"scope":"project", "enabled":false}),
                                    nanobug::commands::Call::user(nanobug::commands::Source::Menu),
                                    window,
                                    cx,
                                )
                                .into_ready()
                                .unwrap()?;
                            ensure!(
                                workspace.terminal_keys_active()
                                    && workspace.accepts_text_input(window, cx)
                            );
                            ensure!(!workspace.shortcut_context().vim);
                            workspace.replace_and_mark_text_in_range(
                                None,
                                "zhong",
                                Some(5..5),
                                window,
                                cx,
                            );
                            ensure!(workspace.marked_text_range(window, cx) == Some(0..5));
                            workspace.replace_text_in_range(None, "中文", window, cx);
                            ensure!(workspace.marked_text_range(window, cx).is_none());
                            press(workspace, "enter", window, cx)?;
                            Ok(())
                        })
                    })??;
                }
                Ok(())
            },
        )
    }
}
