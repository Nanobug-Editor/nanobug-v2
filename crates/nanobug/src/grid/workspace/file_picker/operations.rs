//! Access to the picker-owned selection and transfer history. Never borrow the Explorer clipboard.
use super::{Operation, PickerSession, PromptKind, Workspace};
use crate::grid::{render::MessageLevel, windows::file_picker::Delete};
use nanobug::{
    commands::{Execution, Failure, Invocation, Ui},
    filesystem::TransferKind,
    i18n,
};
use serde_json::Value;
use std::{collections::HashSet, path::PathBuf};

impl PickerSession {
    pub(in crate::grid::workspace) fn allows_file_action(
        &self,
        req: &Invocation,
        root: bool,
        current: bool,
    ) -> bool {
        if !self.owns(req)
            || self.state.busy
            || self.operation
            || self.previewing_file()
            || self.state.prompt.is_some()
            || self.state.delete.is_some()
            || self.state.directory().is_none()
            || root
        {
            return false;
        }
        match req.id.as_str() {
            "files.copy" | "files.cut" => {
                if current {
                    self.state.entry().is_some()
                } else {
                    !self.state.marked.is_empty()
                }
            }
            "files.paste" => self.transfers.can_paste(),
            "files.undo_transfer" | "files.redo_transfer" => {
                self.transfers.can_replay(req.id == "files.redo_transfer")
            }
            "files.rename" => self
                .state
                .entry()
                .is_some_and(|e| e.path.file_name().and_then(|n| n.to_str()).is_some()),
            "files.create" => true,
            "files.delete" | "files.trash" => {
                self.state.entry().is_some() || !self.state.marked.is_empty()
            }
            _ => false,
        }
    }

    pub(in crate::grid::workspace) fn picker_mutation_paths(&self, id: &str) -> Vec<PathBuf> {
        if id == "files.create" {
            return Vec::new();
        }
        if id == "files.rename" || self.state.marked.is_empty() {
            return self
                .state
                .entry()
                .map(|e| e.path.clone())
                .into_iter()
                .collect();
        }
        let mut paths = self
            .state
            .marked
            .iter()
            .filter(|path| {
                !path
                    .ancestors()
                    .skip(1)
                    .any(|parent| self.state.marked.contains(parent))
            })
            .cloned()
            .collect::<Vec<_>>();
        paths.sort();
        paths
    }

    pub(in crate::grid::workspace) fn finish_picker_question(&mut self) -> Option<String> {
        self.state.composition.clear();
        self.state.delete = None;
        self.state.reset_preview_scroll();
        self.state.prompt.take().and_then(|prompt| {
            if let PromptKind::Rename(path) = &prompt.kind
                && !self.state.entry().is_some_and(|entry| entry.path == *path)
            {
                return None;
            }
            Some(prompt.value)
        })
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn perform_picker_transfer(
        &mut self,
        req: &Invocation,
        current: bool,
        ui: Ui<'_, '_, Self>,
    ) -> Execution {
        let session = self.file_picker.as_mut().unwrap();
        let (window, cx) = (ui.window, ui.cx);
        let op = match req.id.as_str() {
            "files.paste" => Operation::Paste,
            "files.undo_transfer" | "files.redo_transfer" => {
                Operation::Replay(req.id == "files.redo_transfer")
            }
            _ => {
                let cut = req.id == "files.cut";
                let kind = if cut {
                    TransferKind::Cut
                } else {
                    TransferKind::Copy
                };
                let paths;
                let selected = if current {
                    paths = HashSet::from([session.state.entry().unwrap().path.clone()]);
                    &paths
                } else {
                    &session.state.marked
                };
                let (level, message, result) = match session.transfers.capture(selected, kind) {
                    Ok(count) => (
                        MessageLevel::Info,
                        i18n::format(
                            if cut { "manager.cut" } else { "manager.copied" },
                            &[("count", &count)],
                        ),
                        Ok(Value::Null),
                    ),
                    Err(error) => (
                        MessageLevel::Warning,
                        error.to_string(),
                        Err(Failure::failed("transfer_capture_failed")),
                    ),
                };
                self.show_picker_message(level, message, window, cx);
                self.update_picker(window, cx);
                return Execution::ready(result);
            }
        };
        self.run_picker_operation(op, req, window, cx)
    }

    pub(in crate::grid::workspace) fn start_picker_question(
        &mut self,
        id: &str,
        paths: Vec<PathBuf>,
        ui: Ui<'_, '_, Self>,
    ) {
        let state = &mut self.file_picker.as_mut().unwrap().state;
        match id {
            "files.create" => self.start_picker_prompt(PromptKind::Create, String::new(), 0),
            "files.rename" => {
                let entry = state.entry().unwrap();
                let name = entry.path.file_name().and_then(|n| n.to_str()).unwrap();
                let end = if entry.directory {
                    name.len()
                } else {
                    entry
                        .path
                        .file_stem()
                        .and_then(|n| n.to_str())
                        .map_or(name.len(), str::len)
                };
                let kind = PromptKind::Rename(entry.path.clone());
                let name = name.to_owned();
                self.start_picker_prompt(kind, name, end);
            }
            _ => {
                state.reset_preview_scroll();
                state.delete = Some(Delete {
                    paths,
                    permanent: id == "files.delete",
                });
            }
        }
        self.update_picker(ui.window, ui.cx);
    }

    pub(in crate::grid::workspace) fn run_picker_mutation(
        &mut self,
        req: &Invocation,
        name: Option<String>,
        folder: bool,
        ui: Ui<'_, '_, Self>,
    ) -> Execution {
        let session = self.file_picker.as_ref().unwrap();
        let operation = match req.id.as_str() {
            "files.create" => {
                let mut name = name.unwrap();
                if folder && !name.ends_with(['/', '\\']) {
                    name.push('/');
                }
                Operation::Create(name)
            }
            "files.rename" => {
                Operation::Rename(session.state.entry().unwrap().path.clone(), name.unwrap())
            }
            _ => Operation::Delete(Delete {
                paths: session.picker_mutation_paths(&req.id),
                permanent: req.id == "files.delete",
            }),
        };
        self.run_picker_operation(operation, req, ui.window, ui.cx)
    }
}
