//! Own local navigation and return only file or buffer work to the workspace.

use super::{Comparison, Effect, HistoryWindow, Loading, Scope};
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
    Compare {
        entry: HistoryEntry,
    },
    /// Select or expand a path in the project's actual file manager.
    Browse {
        path: PathBuf,
        activate: bool,
    },
    /// Revalidate and apply the prepared comparison replacement.
    Restore {
        save: bool,
        options: super::RestoreOptions,
    },
    Prepare {
        entries: Vec<HistoryEntry>,
        before: bool,
    },
    ApplyPlan {
        skip: bool,
        save: bool,
    },
    Recheck(super::RestoreOptions),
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
        !self.confirming
            && self.filter_draft.is_none()
            && self.label_prompt.is_none()
            && !self.menu
            && !self.panel.menu_open()
    }

    /// Translate native `action` and `argument` into local navigation or a checked I/O request.
    pub(in crate::grid) fn handle_action(
        &mut self,
        action: &str,
        argument: &Value,
    ) -> anyhow::Result<Request> {
        match action {
            key if key.starts_with("filter") => self.filter_action(key, argument)?,
            "browse" | "browse_open" => {
                return Ok(self.browse_request(action, argument));
            }
            "preview_change" | "open_change" | "click_change" => {
                return Ok(self.change_request(action, argument));
            }
            "mark_change" => {
                self.mark_change(argument);
                return Ok(self.change_request("preview_change", argument));
            }
            "select" => self.select(argument),
            "compare" if self.loading.is_none() => {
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
                } else if self.comparison.is_some()
                    || self.changes.is_some()
                    || matches!(self.loading, Some(Loading::Detail(_)))
                {
                    self.loading = None;
                    self.previews.focus(None);
                    self.comparison = None;
                    self.changes = None;
                    self.cancel_prompt();
                } else {
                    return Ok(Request::Close);
                }
            }
            "change_scope" => {
                if let Some(changes) = &self.changes
                    && changes.switchable()
                {
                    self.menu = false;
                    return Ok(self.change_scope(!changes.all));
                }
            }
            "toggle_snapshots" => {
                if matches!(self.loading, Some(Loading::Detail(_))) {
                    self.loading = None;
                }
                if self.all_snapshots {
                    self.selected = self.formal_selection.take();
                } else {
                    self.formal_selection = self.selected.clone();
                }
                self.all_snapshots = !self.all_snapshots;
                self.changes = None;
                self.comparison = None;
                self.index_records();
                self.cancel_prompt();
            }
            "toggle_compare" => {
                if let Some(detail) = &mut self.comparison
                    && detail.before.is_some()
                    && !self.confirming
                {
                    detail.live = !detail.live;
                    detail.selection = None;
                    detail.replacement = None;
                    self.rebuild(None);
                }
            }
            "restore" | "restore_before" | "restore_all" | "restore_before_all" => {
                if self.loading.is_some() {
                    return Ok(Request::None);
                }
                self.options = Default::default();
                let before = matches!(action, "restore_before" | "restore_before_all");
                let whole = matches!(action, "restore_all" | "restore_before_all");
                if whole || self.panel.focus() == "changes" || self.panel.focus() == "actions" {
                    let entries = self.restore_members(whole);
                    if !entries.is_empty() {
                        return Ok(Request::Prepare { entries, before });
                    }
                }
                self.begin_restore(before, argument)?;
            }
            "restore_paths" | "restore_remove" if self.confirming => {
                if action == "restore_paths" {
                    self.options.paths = !self.options.paths;
                } else {
                    self.options.remove = !self.options.remove;
                }
                if self.review.is_some() {
                    return Ok(Request::Recheck(self.options));
                }
                self.rebuild(None);
            }
            "confirm" | "confirm_save" | "skip" | "skip_save" if self.review.is_some() => {
                return Ok(Request::ApplyPlan {
                    skip: action.starts_with("skip"),
                    save: action.ends_with("_save"),
                });
            }
            "confirm" | "confirm_save" if self.confirming => {
                return Ok(Request::Restore {
                    save: action == "confirm_save",
                    options: self.options,
                });
            }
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
        self.previews.insert(
            comparison.entry.clone(),
            std::sync::Arc::clone(&comparison.bytes),
            comparison.bytes.capacity(),
        );
        self.comparison = Some(comparison);
        self.confirming = false;
        self.loading = None;
        self.rebuild(Some(if self.changes.is_some() {
            "changes"
        } else {
            "current"
        }));
    }

    /// Retain the preview after a failed action and keep editable label errors in their input.
    pub(in crate::grid) fn action_failed(&mut self) {
        self.review = None;
        self.confirming = false;
        if self.label_prompt.is_none() && self.filter_draft.is_none() {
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
        if self.filter_draft.is_some() {
            let action = match key.key.as_str() {
                "escape" => "filter_cancel",
                "enter" if self.panel.focus() != "filter-options" => "filter_apply",
                "tab" => {
                    let fields = ["filter-query", "filter-from", "filter-to", "filter-options"];
                    let current = fields
                        .iter()
                        .position(|id| *id == self.panel.focus())
                        .unwrap_or_default();
                    let next = (current + if key.modifiers.shift { 3 } else { 1 }) % fields.len();
                    self.rebuild(Some(fields[next]));
                    self.focus_filter_field();
                    return true;
                }
                _ => return false,
            };
            self.pending.push(Effect::Action {
                pane: self.panel.focus().into(),
                action: action.into(),
                argument: Value::Null,
            });
            return true;
        }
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
    fn begin_restore(&mut self, before: bool, argument: &Value) -> anyhow::Result<()> {
        if let Some(detail) = self.comparison.as_mut() {
            let visual = self
                .panel
                .editor()
                .is_some_and(|editor| editor.vim().selection().is_some());
            let pane = argument.get("pane").and_then(Value::as_str);
            let lines = argument.get("lines").and_then(Value::as_array);
            detail.restore_before = before || (visual && !detail.live && pane == Some("current"));
            if detail.restore_before {
                anyhow::ensure!(
                    detail.before.is_some(),
                    i18n::text("file_history.no_before")
                );
            }
            let selection = if visual {
                anyhow::ensure!(
                    argument["fold_placeholder"] != true
                        && ((!detail.restore_before && pane == Some("snapshot"))
                            || (detail.restore_before && !detail.live && pane == Some("current"))),
                    i18n::text("file_history.selection_invalid")
                );
                lines.and_then(|lines| {
                    Some(
                        usize::try_from(lines.first()?.as_u64()?).ok()?
                            ..usize::try_from(lines.get(1)?.as_u64()?).ok()?,
                    )
                })
            } else {
                None
            };
            detail.replacement = selection
                .clone()
                .map(|range| detail.selected_bytes(range))
                .transpose()?;
            detail.selection = selection;
            self.confirming = true;
            self.rebuild(None);
        }
        Ok(())
    }

    /// Dismiss transient controls and restore the existing list or comparison focus.
    fn cancel_prompt(&mut self) {
        self.review = None;
        self.confirming = false;
        self.menu = false;
        self.label_prompt = None;
        self.rebuild(Some(if self.changes.is_some() {
            "changes"
        } else if self.comparison.is_some() {
            "current"
        } else {
            "history"
        }));
    }

    /// Publish a label input and enter its native insert mode without exposing editor state.
    fn focus_label(&mut self) {
        self.rebuild(Some("label-input"));
        if let Some(editor) = self.panel.editor_mut() {
            editor.edit(|vim, register| vim.key("i", register));
        }
    }
}
