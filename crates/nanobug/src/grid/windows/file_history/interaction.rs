//! Own local navigation and return only file or buffer work to the workspace.

use super::{Comparison, Effect, HistoryWindow, Scope};
use nanobug::{file_history::HistoryEntry, i18n};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Read-only history query; storage remains outside the window.
pub(in crate::grid) enum Query<'a> {
    /// One logical file, following recorded renames.
    File(&'a Path),
    /// All entries below this directory.
    Directory(&'a Path),
    /// Every entry in the retained project.
    Project,
}

/// An operation requiring project storage or live editor access.
pub(in crate::grid) enum Request {
    /// A local action was fully handled by the window.
    None,
    /// Return to the underlying workspace.
    Close,
    /// Load an immutable version and the current contents at its live path.
    Compare { entry: HistoryEntry },
    /// Select or expand a path in the project's actual file manager.
    Browse {
        path: PathBuf,
        activate: bool,
    },
    /// Revalidate and apply the prepared comparison replacement.
    Restore,
    /// Open the selected immutable snapshot as a read-only buffer.
    OpenSnapshot,
    /// Capture the current file contents with a checked user label.
    Checkpoint {
        path: PathBuf,
        entry: Option<HistoryEntry>,
        label: String,
    },
    /// Resolve the selected identity before narrowing a project list to one file.
    FocusFile(HistoryEntry),
    /// Refresh the window's current query.
    Refresh,
}

impl HistoryWindow {
    /// Browsing and comparison are docked views. Only a nested prompt or menu owns input.
    pub(in crate::grid) fn can_leave(&self) -> bool {
        !self.confirming && self.label_prompt.is_none() && !self.menu && !self.panel.menu_open()
    }

    /// Translate native `action` and `argument` into local navigation or a checked I/O request.
    pub(in crate::grid) fn handle_action(
        &mut self,
        action: &str,
        argument: &Value,
    ) -> anyhow::Result<Request> {
        match action {
            "browse" | "browse_open" => {
                return Ok(self.browse_request(action, argument));
            }
            "preview_change" | "open_change" | "click_change" => {
                return Ok(self.change_request(action, argument));
            }
            "select" => self.select(argument),
            "toggle_group" | "click_record" => {
                self.select(argument);
                self.toggle_group(action == "click_record");
            }
            "compare" => {
                self.select(argument);
                let entry = self
                    .selected_entry()
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!(i18n::text("file_history.empty")))?;
                return Ok(self.open_record(entry));
            }
            "back" => {
                if self.changes.is_some()
                    && self.panel.focus() != "changes"
                    && self.label_prompt.is_none()
                {
                    self.rebuild(Some("changes"));
                } else if self.label_prompt.take().is_some() {
                    self.cancel_prompt();
                } else if self.comparison.is_some() || self.changes.is_some() {
                    self.comparison = None;
                    self.changes = None;
                    self.cancel_prompt();
                } else {
                    return Ok(Request::Close);
                }
            }
            "restore" => self.begin_restore(argument)?,
            "confirm" if self.confirming => return Ok(Request::Restore),
            "open" => return Ok(Request::OpenSnapshot),
            "menu" => {
                self.menu = true;
                self.rebuild(None);
            }
            "cancel" => self.cancel_prompt(),
            "label" => {
                anyhow::ensure!(
                    self.label_path().is_some(),
                    i18n::text("file_history.select_first")
                );
                self.menu = false;
                self.label_prompt = Some(String::new());
                self.focus_label();
            }
            "label_changed" if self.label_prompt.is_some() => {
                self.label_prompt = Some(
                    argument
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .into(),
                );
            }
            "label_confirm" => {
                let label = self.label_prompt.as_deref().unwrap_or_default().trim();
                anyhow::ensure!(
                    !label.is_empty() && !label.chars().any(char::is_control),
                    i18n::text("file_history.label_invalid")
                );
                let path = self
                    .label_path()
                    .ok_or_else(|| anyhow::anyhow!(i18n::text("file_history.select_first")))?
                    .to_owned();
                let entry = self
                    .comparison
                    .as_ref()
                    .map(|detail| &detail.entry)
                    .or_else(|| self.selected_entry())
                    .cloned();
                return Ok(Request::Checkpoint {
                    path,
                    entry,
                    label: label.into(),
                });
            }
            "scope_file" | "scope_directory" | "scope_project" | "refresh" => {
                self.menu = false;
                self.scope = match action {
                    "scope_file" => {
                        if let Some(entry) = self
                            .comparison
                            .as_ref()
                            .map(|detail| &detail.entry)
                            .or_else(|| self.selected_entry())
                            .cloned()
                        {
                            return Ok(Request::FocusFile(entry));
                        }
                        self.path = self
                            .label_path()
                            .ok_or_else(|| {
                                anyhow::anyhow!(i18n::text("file_history.select_first"))
                            })?
                            .to_owned();
                        self.file_target = true;
                        Scope::File
                    }
                    "scope_directory" => Scope::Directory,
                    "scope_project" => Scope::Project,
                    _ => self.scope,
                };
                return Ok(Request::Refresh);
            }
            _ => {}
        }
        Ok(Request::None)
    }

    /// Complete a checked comparison load and focus the current source.
    pub(in crate::grid) fn show_comparison(&mut self, comparison: Comparison) {
        self.comparison = Some(comparison);
        self.confirming = false;
        self.rebuild(Some(if self.changes.is_some() {
            "changes"
        } else {
            "current"
        }));
    }

    /// Retain the preview after a failed action and keep editable label errors in their input.
    pub(in crate::grid) fn action_failed(&mut self) {
        self.confirming = false;
        if self.label_prompt.is_none() {
            self.rebuild(
                (self.changes.is_some() && self.comparison.is_none()).then_some("changes"),
            );
        }
    }

    /// Narrow to a resolved live `path` after the workspace looks up its logical identity.
    pub(in crate::grid) fn focus_file(&mut self, path: PathBuf) {
        self.directory = path.parent().unwrap_or(&self.project).to_owned();
        self.path = path;
        self.file_target = true;
        self.scope = Scope::File;
    }

    /// Resolve the current immutable detail for workspace reads and restoration checks.
    pub(in crate::grid) fn comparison(&self) -> Option<&Comparison> {
        self.comparison.as_ref()
    }

    /// Project storage scope retained while the user changes local list scopes.
    pub(in crate::grid) fn project(&self) -> &Path {
        &self.project
    }

    /// Live project whose buffers were visible when history opened.
    pub(in crate::grid) fn owner(&self) -> u64 {
        self.owner
    }

    /// Describe the list query without inspecting the filesystem from the window.
    pub(in crate::grid) fn query(&self) -> Query<'_> {
        match self.scope {
            Scope::File => Query::File(&self.path),
            Scope::Directory => Query::Directory(&self.directory),
            Scope::Project => Query::Project,
        }
    }

    /// Consume direct single-line prompt controls before the text editor inserts a newline.
    pub(in crate::grid) fn prompt_key(&mut self, key: &gpui::Keystroke) -> bool {
        if self.label_prompt.is_none() {
            return false;
        }
        let action = if key.key == "escape" {
            "cancel"
        } else if key.key == "enter" && self.panel.focus() == "label-input" {
            "label_confirm"
        } else {
            return false;
        };
        self.pending.push(Effect::Action {
            pane: "label-input".into(),
            action: action.into(),
            argument: Value::Null,
        });
        true
    }

    /// Keep only revision identities belonging to the current list.
    fn select(&mut self, argument: &Value) {
        if let Some(id) = argument.get("id").and_then(Value::as_str)
            && self.visible_records().any(|row| row.id == id)
        {
            self.selected = Some(id.into());
        }
    }

    /// Prepare an immutable replacement before the confirmation menu changes native focus.
    fn begin_restore(&mut self, argument: &Value) -> anyhow::Result<()> {
        if let Some(detail) = self.comparison.as_mut() {
            let lines = argument.get("lines").and_then(Value::as_array);
            let selection = if argument.get("pane").and_then(Value::as_str) == Some("snapshot") {
                lines.and_then(|lines| {
                    Some(
                        usize::try_from(lines.first()?.as_u64()?).ok()?
                            ..usize::try_from(lines.get(1)?.as_u64()?).ok()?,
                    )
                })
            } else {
                None
            };
            detail.replacement = Some(if let Some(selection) = &selection {
                detail.selected_bytes(selection.clone())?
            } else {
                (*detail.bytes).clone()
            });
            detail.selection = selection;
            self.confirming = true;
            self.rebuild(None);
        }
        Ok(())
    }

    /// Dismiss transient controls and restore the existing list or comparison focus.
    fn cancel_prompt(&mut self) {
        self.confirming = false;
        self.menu = false;
        self.label_prompt = None;
        self.rebuild(Some(
            if self.changes.is_some() && self.comparison.is_none() {
                "changes"
            } else if self.comparison.is_some() {
                "current"
            } else {
                "history"
            },
        ));
    }

    /// Publish a label input and enter its native insert mode without exposing editor state.
    fn focus_label(&mut self) {
        self.rebuild(Some("label-input"));
        if let Some(editor) = self.panel.editor_mut() {
            editor.edit(|vim, register| vim.key("i", register));
        }
    }
}
