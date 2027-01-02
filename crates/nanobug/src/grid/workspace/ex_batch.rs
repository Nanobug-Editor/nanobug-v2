//! Apply Ex list commands in Session order and retain a version-checked undo receipt.

use super::{Workspace, edit_history::Kind, editor_splits::PaneId};
use gpui::{Context, Window};
use nanobug::{
    document::EditGroup,
    i18n,
    vim::{Action, ArgumentCommand, BatchScope, Vim},
};

/// Target selected once for a list command, with its one-based Ex address.
enum Target {
    Argument(usize, std::path::PathBuf),
    Buffer(u64),
    Window(PaneId),
    Tabpage(usize, Option<u64>),
}

/// A suspended batch owns its remaining work. No view or edit group is kept active
/// while the user is free to type and the formatter is running.
struct Batch {
    session: u64,
    group: EditGroup,
    targets: std::collections::VecDeque<Target>,
    lines: Vec<String>,
    line: usize,
}

impl Workspace {
    /// Repeat `commands` over the objects of `scope` in `addresses`, stopping at the first error.
    pub(super) fn run_ex_batch(
        &mut self,
        scope: BatchScope,
        addresses: &str,
        commands: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ex_batch_active {
            self.set_status(i18n::text("ex.batch_structure").into());
            return;
        }
        let project = self.projects.active();
        let session = project.plugin_scope;
        let current_buffer = project.editor.vim().doc.buffer_number();
        let (targets, current) = match scope {
            BatchScope::Arguments => (
                project
                    .arguments
                    .files(project.active_editor_id())
                    .iter()
                    .enumerate()
                    .map(|(index, path)| {
                        (index as u64 + 1, Target::Argument(index + 1, path.clone()))
                    })
                    .collect::<Vec<_>>(),
                project.arguments.index(project.active_editor_id()) as u64 + 1,
            ),
            BatchScope::Buffers => (
                project
                    .session_buffer_entries()
                    .into_iter()
                    .filter(|(_, buffer)| buffer.supports_shared_view())
                    .map(|(number, _)| (number, Target::Buffer(number)))
                    .collect(),
                current_buffer,
            ),
            BatchScope::Windows => {
                let mut current = 1;
                let targets = project
                    .page_editors()
                    .enumerate()
                    .map(|(index, (pane, _))| {
                        let address = index as u64 + 1;
                        if pane == project.active_editor_id() {
                            current = address;
                        }
                        (address, Target::Window(pane))
                    })
                    .collect();
                (targets, current)
            }
            BatchScope::Tabpages => (
                (0..project.page_count())
                    .map(|page| {
                        let opening = project
                            .tabpage_editors(page)
                            .next()
                            .map(|e| e.vim().doc.opening);
                        (page as u64 + 1, Target::Tabpage(page, opening))
                    })
                    .collect(),
                project.active_page() as u64 + 1,
            ),
        };
        let last = targets.last().map_or(0, |(address, _)| *address);
        let Some((first, last)) = batch_bounds(addresses, current, last) else {
            self.set_status(i18n::text("ex.batch_range").into());
            return;
        };
        let batch = Batch {
            session,
            group: EditGroup::current().unwrap_or_default(),
            targets: targets
                .into_iter()
                .filter(|(address, _)| (first..=last).contains(address))
                .map(|(_, target)| target)
                .collect(),
            lines: Vim::ex_statements(commands)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect(),
            line: 0,
        };
        self.advance_ex_batch(batch, window, cx);
    }

    fn advance_ex_batch(&mut self, mut batch: Batch, window: &mut Window, cx: &mut Context<Self>) {
        self.ex_batch_active = true;
        while !batch.lines.is_empty() {
            if batch.line == 0 {
                let Some(target) = batch.targets.pop_front() else {
                    break;
                };
                if !self.select_batch_target(target, window, cx) {
                    break;
                }
            }
            let line = &batch.lines[batch.line];
            let ok = batch
                .group
                .run(|| self.execute_batch_line(line, window, cx));
            batch.line = (batch.line + 1) % batch.lines.len();
            if self.pending_ex.is_some() {
                self.ex_batch_active = false;
                self.defer_ex_batch(
                    (batch.session, batch.group),
                    Box::new(move |ws, window, cx, failure| {
                        if let Some(message) = failure {
                            ws.set_status(message);
                            ws.record_edit_group(batch.session, batch.group, Kind::Batch);
                        } else {
                            ws.advance_ex_batch(batch, window, cx);
                        }
                    }),
                    window,
                    cx,
                );
                return;
            }
            if !ok {
                break;
            }
        }
        self.ex_batch_active = false;
        self.record_edit_group(batch.session, batch.group, Kind::Batch);
    }

    /// Reveal a batch target in its editor without opening extra splits.
    fn select_batch_target(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        self.set_status(String::new());
        match target {
            Target::Argument(index, path) => {
                let project = self.projects.active();
                if project.arguments.get(project.active_editor_id(), index - 1)
                    != Some(path.as_path())
                {
                    self.set_status(i18n::text("ex.batch_structure").into());
                    return false;
                }
                self.argument_list_command(
                    ArgumentCommand::At,
                    Some(index),
                    String::new(),
                    window,
                    cx,
                );
            }
            Target::Buffer(number) => {
                if !self
                    .allow_split_file_open(&super::projects::SplitDocument::SessionBuffer(number))
                {
                    return false;
                }
                if !self
                    .projects
                    .active_mut()
                    .select_session_buffer(number, now)
                {
                    self.set_status(i18n::text("vim_bracket.no_buffer").into());
                }
            }
            Target::Window(pane) => {
                if self.projects.active().editor_by_id(pane).is_none() {
                    self.set_status(i18n::text("ex.batch_structure").into());
                    return false;
                }
                self.projects.active_mut().focus_editor_by_id(pane, now);
            }
            Target::Tabpage(page, opening) => {
                let project = self.projects.active();
                if page >= project.page_count()
                    || project
                        .tabpage_editors(page)
                        .next()
                        .map(|e| e.vim().doc.opening)
                        != opening
                {
                    self.set_status(i18n::text("ex.batch_structure").into());
                    return false;
                }
                self.projects.active_mut().select_page(page, now);
            }
        }
        self.activate_input_mappings();
        self.projects.active().status.is_empty()
    }

    /// Execute one statement within the batch's document edit group.
    fn execute_batch_line(
        &mut self,
        line: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let project = self.projects.active_mut();
        project.refresh_shared_documents();
        let edit = project
            .editor
            .edit(|vim, register| vim.execute_ex_line(line, register));
        if disrupts_batch(&edit.action) {
            self.set_status(i18n::text("ex.batch_structure").into());
            return false;
        }
        // A routed range edit establishes its error/confirmation only after dispatch.
        if !project.editor.vim().ex_failed()
            && !project.editor.vim().substitute_confirmation_active()
        {
            self.apply_edit(edit, window, cx);
        }
        let project = self.projects.active_mut();
        if project.editor.vim().substitute_confirmation_active() {
            project.editor.edit(|vim, _| {
                vim.cancel_pending();
                Action::None
            });
            self.set_status(i18n::text("ex.batch_confirm").into());
        } else if project.editor.vim().ex_failed() {
            let error = project.editor.vim().message.clone();
            self.set_status(error);
        }
        self.projects.active().status.is_empty() && !self.vim_stopped()
    }

    /// Restore the last batch in memory after checking every modified buffer's revision.
    pub(super) fn undo_ex_batch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let status = match self.undo_group_from_ex(Kind::Batch, window, cx) {
            Ok(()) => String::new(),
            Err(error) if error.code == "empty_group_history" => i18n::text("ex.no_batch").into(),
            Err(_) => i18n::text("ex.batch_stale").into(),
        };
        self.set_status(status);
    }
}

/// Address the full list for an empty range and support Ex's current and last markers.
fn batch_bounds(range: &str, current: u64, last: u64) -> Option<(u64, u64)> {
    if matches!(range, "" | "%") {
        return Some((1, last));
    }
    let parse = |word: &str| match word.trim() {
        "." => Some(current),
        "$" => Some(last),
        number => number.parse().ok(),
    };
    let (start, end) = range.split_once(',').unwrap_or((range, range));
    let start = parse(start)?;
    let end = parse(end)?;
    (start > 0 && end >= start && end <= last).then_some((start, end))
}

/// List commands keep their iteration targets valid until the last visit.
fn disrupts_batch(action: &Action) -> bool {
    matches!(
        action,
        Action::Arguments { .. }
            | Action::RunBatch { .. }
            | Action::UndoBatch
            | Action::Close(_)
            | Action::CloseWindow(_)
            | Action::QuitAll(_)
            | Action::QuitWithCode(_)
            | Action::Restart { .. }
            | Action::SaveClose
            | Action::WriteFile { close: true, .. }
            | Action::WriteQuitAll
            | Action::DeleteBuffer { .. }
            | Action::Open(_)
            | Action::OpenFile(..)
            | Action::OpenFileMark { .. }
            | Action::EmptyBuffer
            | Action::EmptySplit(_)
            | Action::Split { .. }
            | Action::Only
            | Action::WindowCommand { .. }
            | Action::TabNew(_)
            | Action::TabNavigate(..)
            | Action::TabEndpoint(_)
            | Action::TabMove(_)
            | Action::TabClose
            | Action::TabOnly
            | Action::Source { .. }
            | Action::Runtime { .. }
            | Action::SelectBuffer(_)
            | Action::NavigateBuffer { .. }
            | Action::ListBuffers
            | Action::ListTabs
            | Action::ShowListing(_)
            | Action::Sign(
                nanobug::vim::SignCommand::List { .. }
                    | nanobug::vim::SignCommand::ListPlaced { .. }
                    | nanobug::vim::SignCommand::Jump { .. }
            )
            | Action::EditableListing(_)
            | Action::IncludeSplit { .. }
            | Action::Files(_)
            | Action::BufferLifecycle(_)
            | Action::SessionExport(_)
            | Action::UndoFile { .. }
            | Action::WindowModified { .. }
            | Action::ExState { .. }
            | Action::MessageModified { .. }
            | Action::WindowExtras(_)
            | Action::Shell(_)
            | Action::RegisterEx(_)
            | Action::ExPipeline(_)
            | Action::UserEx { .. }
            | Action::Autocmd { .. }
            | Action::NoAutocmd(_)
            | Action::ClipboardEx
            | Action::FinishSource
            | Action::ListScripts
            | Action::EditSourcedScript { .. }
            | Action::Help(_)
            | Action::HelpTags { .. }
            | Action::CheckHealth(_)
            | Action::TerminalOpen(_)
            | Action::VimMenu { .. }
            | Action::Filter { .. }
            | Action::Sleep(_)
            | Action::Format(_)
            | Action::PreviewOpen(_)
            | Action::PreviewClose
    )
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::grid::workspace::native_test;
    use anyhow::{Result, ensure};
    use nanobug::plugins::session::Options;
    use std::fs;

    /// A confirmation request stops before another target can receive a hidden prompt.
    #[test]
    #[ignore = "requires Windows DirectWrite and DirectX"]
    fn native_ex_batch_stops_before_leaving_a_confirmation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("project");
        fs::create_dir(&root)?;
        fs::write(root.join("a.txt"), "one\none\n")?;
        fs::write(root.join("b.txt"), "one\n")?;
        let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
        native_test::run_async(
            root,
            options,
            |_| {},
            async move |handle, app| {
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        workspace.run_vim(
                            |vim, register| vim.execute_ex_line("args a.txt b.txt", register),
                            window,
                            cx,
                        );
                        workspace.run_vim(
                            |vim, register| vim.execute_ex_line("argdo %s/one/two/gc", register),
                            window,
                            cx,
                        );
                        let project = workspace.projects.active();
                        ensure!(project.status == i18n::text("ex.batch_confirm"));
                        ensure!(project.editor.vim().doc.text == "one\none\n");
                        ensure!(!project.editor.vim().substitute_confirmation_active());
                        ensure!(project.session_buffers().iter().all(|(pane, index)| {
                            let buffer = &project.editor_by_id(*pane).unwrap().buffers()[*index];
                            buffer
                                .vim
                                .doc
                                .path
                                .as_ref()
                                .is_none_or(|path| !path.ends_with("b.txt"))
                        }));
                        Ok(())
                    })
                })?
            },
        )
    }
}
