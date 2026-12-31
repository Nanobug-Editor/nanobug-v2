//! Access to local draft checkpoints in the editor workspace.

use super::{Draft, Record, Workspace, Writer};
use crate::grid::workspace::command_bus::HostRegistry;
use anyhow::{Context as _, ensure};
use gpui::{Context, Window};
use nanobug::filesystem::display_path;
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, History, Invocation, NoArgs, Parameter,
        Risk, TargetKind, Type, Ui, declare_commands,
    },
    document::Document,
    i18n,
    vim::{Action, RecoveryCommand},
};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

#[derive(serde::Serialize, serde::Deserialize)]
struct Restore {
    path: String,
    force: bool,
}

declare_commands! {
    pub(in crate::grid::workspace) fn register_commands(registry: &mut HostRegistry) {
        const CHECKPOINT: Command<NoArgs, ()> = "recovery.checkpoint" {
            definition: Definition::new("commands.recovery_checkpoint", TargetKind::Document)
                .permission("recovery.checkpoint").risk(Risk::Medium).history(History::Irreversible),
            available: current,
            handler: |ws, ui, invocation, _| {
                let result = ws.preserve_draft();
                ws.report_recovery(result, invocation, ui)
            },
        }
        const LIST: Command<NoArgs, Vec<String>> = "recovery.list" {
            definition: Definition::new("commands.recovery_list", TargetKind::Document)
                .permission("recovery.list").risk(Risk::Low)
                .returns(Type::List(Box::new(Type::String))),
            available: current,
            handler: list,
        }
        const RESTORE: Command<Restore, ()> = "recovery.restore" {
            definition: Definition::new("commands.recovery_restore", TargetKind::Document)
                .permission("recovery.restore").risk(Risk::Medium)
                .parameter(Parameter::new("path", Type::String).default_value(""))
                .parameter(Parameter::new("force", Type::Bool).default_value(false).risk_when(true, Risk::High))
                .history(History::Conditional("document".into())),
            available: current,
            handler: |ws, ui, invocation, args| {
                let path = if invocation.is_command_line() {
                    args.path
                } else {
                    args.path.replace(' ', "\\ ")
                };
                let result = ws.recover_buffer(&path, args.force, ui.window, ui.cx);
                ws.report_recovery(result, invocation, ui)
            },
        }
    }
}

fn current<T>(ws: &Workspace, invocation: &Invocation, _: &T) -> CommandResult<()> {
    if !ws.current_file(&invocation.target) || ws.modal_open() {
        return Err(Failure::unavailable("inactive_target"));
    }
    Ok(())
}

fn list(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    invocation: &Invocation,
    _: NoArgs,
) -> Execution<Vec<String>> {
    if invocation.is_command_line() {
        let result = ws.draft_path();
        let paths = result
            .as_ref()
            .map(|path| vec![path.clone()])
            .map_err(|_| Failure::unavailable("no_checkpoint"));
        ws.report_recovery(result, invocation, ui);
        return Execution::ready(paths);
    }
    let Ok(writer) = ws.recovery_writer() else {
        return Execution::failure(Failure::unavailable("recovery_disabled"));
    };
    let writer = writer.lock().expect("recovery writer");
    let project = ws.projects.active();
    let paths = project
        .session_buffer_entries()
        .into_iter()
        .filter(|(number, buffer)| {
            buffer.vim.swapfile_enabled() && writer.records.contains_key(number)
        })
        .map(|(number, _)| writer.store.path(number))
        .filter(|path| path.is_file())
        .map(|path| display_path(&path).into_owned())
        .collect();
    Execution::success(paths)
}
impl Workspace {
    /// Execute `command` using the active pane and Session for buffer and path resolution.
    pub(in crate::grid::workspace) fn ex_recovery(
        &mut self,
        command: RecoveryCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            RecoveryCommand::Preserve => {
                self.invoke_vim_line(CHECKPOINT, NoArgs {}, window, cx);
            }
            RecoveryCommand::SwapName => {
                self.invoke_vim_line(LIST, NoArgs {}, window, cx);
            }
            RecoveryCommand::Recover { file, force } => {
                self.invoke_vim_line(RESTORE, Restore { path: file, force }, window, cx);
            }
        }
    }

    fn report_recovery(
        &mut self,
        result: anyhow::Result<String>,
        invocation: &Invocation,
        ui: Ui<'_, '_, Self>,
    ) -> Execution<()> {
        use crate::grid::render::MessageLevel;
        let ex = invocation.is_command_line();
        match result {
            Ok(message) => {
                if ex {
                    if self.input_mappings.ex_silence().is_none() {
                        self.set_status(String::new());
                    }
                    self.ex_output_message(&message, true);
                } else {
                    self.show_notice(MessageLevel::Info, message, ui.window, ui.cx);
                }
                Execution::success(())
            }
            Err(error) => {
                if ex {
                    self.set_status(format!("{error:#}"));
                } else {
                    self.show_notice(MessageLevel::Error, format!("{error:#}"), ui.window, ui.cx);
                }
                Execution::failure(Failure::failed("recovery_failed"))
            }
        }
    }

    /// Return this workspace's live recovery writer or explain why it is unavailable.
    fn recovery_writer(&self) -> anyhow::Result<Arc<Mutex<Writer>>> {
        self.recovery.writer.clone().with_context(|| {
            if let Some(error) = &self.recovery.unavailable {
                i18n::format("ex.recovery_error", &[("error", error)])
            } else {
                i18n::text("ex.recovery_disabled").into()
            }
        })
    }

    /// Capture the current shared text and immediately publish its checkpoint.
    fn preserve_draft(&mut self) -> anyhow::Result<String> {
        let writer = self.recovery_writer()?;
        let generation = self.recovery.next_generation();
        let project = self.projects.active_mut();
        project.refresh_shared_documents();
        let buffer = project.editor.buffer();
        ensure!(
            buffer.supports_shared_view() && buffer.vim.swapfile_enabled(),
            i18n::text("ex.recovery_disabled")
        );
        let document = &buffer.vim.doc;
        let id = document.buffer_number();
        let record = Record::new(&project.root, document);
        let draft = Draft {
            scope: record.scope.clone(),
            buffer: document.recovery_draft(),
        };
        let mut writer = writer.lock().expect("recovery writer");
        writer.generation = generation;
        writer.write(id, record, &draft)?;
        let path = writer.store.path(id);
        Ok(i18n::format(
            "ex.recovery_preserved",
            &[("path", &display_path(&path))],
        ))
    }

    /// Report the actual checkpoint path for this buffer, if one exists.
    fn draft_path(&self) -> anyhow::Result<String> {
        let vim = self.projects.active().editor.vim();
        let writer = self.recovery_writer()?;
        let writer = writer.lock().expect("recovery writer");
        let path = writer.store.path(vim.doc.buffer_number());
        ensure!(
            vim.swapfile_enabled() && path.try_exists()?,
            i18n::text("ex.recovery_no_swap")
        );
        Ok(display_path(&path).into_owned())
    }

    /// Load a checkpoint for `file` or the current buffer, with optional dirty-buffer replacement.
    fn recover_buffer(
        &mut self,
        file: &str,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<String> {
        let writer = self.recovery_writer()?;
        let project = self.projects.active_mut();
        project.refresh_shared_documents();
        let editor = &project.editor;
        let scope = project.root.clone();
        let current = editor.vim().doc.path.clone();
        let requested = if file.is_empty() {
            current.clone()
        } else {
            Some(self.file_operand(file).with_context(|| {
                i18n::format("editor.invalid_ex_argument", &[("argument", &file)])
            })?)
        };
        let candidate = {
            let writer = writer.lock().expect("recovery writer");
            let explicit = match requested.as_deref().filter(|_| !file.is_empty()) {
                Some(path) => writer.store.open(path)?,
                None => None,
            };
            if explicit.is_some() {
                explicit
            } else {
                writer.store.find(&scope, requested.as_deref())?
            }
        }
        .with_context(|| i18n::text("ex.recovery_not_found"))?;

        let draft = &candidate.draft.buffer;
        let destination = draft
            .path
            .as_ref()
            .map(|path| path.canonicalize().unwrap_or_else(|_| path.clone()));
        {
            let project = self.projects.active();
            let editor = &project.editor;
            let target = match destination.as_deref() {
                Some(path) => project
                    .number_for_path(path)
                    .and_then(|id| project.session_buffer(id)),
                None if current.is_none() => Some(editor.buffer()),
                None => None,
            };
            if let Some(buffer) = target {
                ensure!(
                    buffer.supports_shared_view(),
                    i18n::text("ex.recovery_disabled")
                );
                ensure!(
                    force || !buffer.vim.doc.modified(),
                    i18n::text("ex.recovery_dirty")
                );
            }
        }
        if !candidate.is_owned() && draft.written_to_disk().unwrap_or(false) {
            return Ok(i18n::text("ex.recovery_already_saved").into());
        }
        let disk_matches = draft.matches_disk().unwrap_or(false);
        if let Some(path) = &destination {
            if current.as_ref() != Some(path)
                && !self
                    .jump_to_file(path, false, |doc| Some(doc.cursor))
                    .unwrap_or(false)
            {
                // A complete draft can still be read when the original file is unreadable or invalid.
                let mut document = Document::new("");
                document.set_ex_filename(Some(path.clone()));
                self.open_recovery_buffer(document);
            }
        } else if current.is_some() {
            self.open_recovery_buffer(Document::new(""));
        }
        self.apply_noswapfile_to_loaded();
        ensure!(
            self.projects
                .active()
                .editor
                .buffer()
                .supports_shared_view(),
            i18n::text("ex.recovery_disabled")
        );
        let mut applied = Ok(());
        self.run_vim(
            |vim, _| {
                applied = vim.doc.recover_draft(draft);
                Action::None
            },
            window,
            cx,
        );
        applied?;

        // Keep the abandoned checkpoint until a replacement is durable.
        if self.projects.active().editor.vim().swapfile_enabled() {
            self.preserve_draft()?;
            if !candidate.is_owned() {
                candidate.remove()?;
            }
        }
        Ok(i18n::text(if disk_matches {
            "ex.recovery_applied"
        } else {
            "ex.recovery_conflict"
        })
        .into())
    }

    /// Bring a prepared `document` into the active window while retaining its other labels.
    fn open_recovery_buffer(&mut self, document: Document) {
        let project = self.projects.active_mut();
        let editor = &mut project.editor;
        let index = editor.retain_document(document);
        let id = editor.buffers()[index].id;
        editor.select_buffer(id, self.scroll_epoch.elapsed().as_secs_f64());
        self.last_cursor_space = None;
    }

    /// Capture existing buffer numbers at the outermost `:noswapfile` dispatch.
    pub(in crate::grid::workspace) fn begin_noswapfile_dispatch(&mut self) -> bool {
        if !self.active_ex_window_modifiers.no_swapfile || self.noswapfile_buffers.is_some() {
            return false;
        }
        self.noswapfile_buffers = Some(self.loaded_recovery_buffers());
        true
    }

    /// Apply the modifier before a new buffer can run callbacks or publish a checkpoint.
    pub(in crate::grid::workspace) fn apply_noswapfile_to_loaded(&mut self) {
        let Some(before) = self.noswapfile_buffers.take() else {
            return;
        };
        let current = self.loaded_recovery_buffers();
        if !current.is_subset(&before) {
            for project in self.projects.iter_mut() {
                project.disable_swap_for_new_buffers(&before);
            }
        }
        self.noswapfile_buffers = Some(current);
    }

    /// Identify currently loaded editable buffer numbers within the workspace.
    fn loaded_recovery_buffers(&self) -> HashSet<u64> {
        self.projects
            .ordered()
            .flat_map(|project| {
                project
                    .session_buffer_entries()
                    .into_iter()
                    .filter_map(move |(id, buffer)| {
                        (buffer.supports_shared_view() && project.session_buffer_loaded(id))
                            .then_some(id)
                    })
            })
            .collect()
    }
}
