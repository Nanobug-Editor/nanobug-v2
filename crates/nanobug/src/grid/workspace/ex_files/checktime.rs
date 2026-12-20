//! Check named Session buffers against disk and confirm a conflicting reload.

use nanobug::filesystem::display_path;
use super::{Action, Context, FileCommand, Window, Workspace, i18n, resolve_buffer};

impl Workspace {
    /// Compare the disk version of all named buffers or the selected buffer in this Session.
    pub(super) fn ex_checktime(
        &mut self,
        command: FileCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selector = if command.arguments.is_empty() {
            command.count.map(|count| count.to_string())
        } else {
            Some(command.arguments)
        };
        let scope = self.projects.active().plugin_scope;
        let project = self.projects.active_mut();
        let number = if let Some(selector) = &selector {
            let Some(number) = resolve_buffer(project, selector) else {
                self.set_status(i18n::text("vim_bracket.no_buffer").into());
                return;
            };
            Some(number)
        } else {
            None
        };
        let mut warnings = Vec::new();
        let mut prompts = Vec::new();
        let mut edits = Vec::new();
        for (pane, index) in project.session_buffers() {
            let Some(editor) = project.editor_by_id_mut(pane) else {
                continue;
            };
            let doc = &editor.buffers()[index].vim.doc;
            let Some(path) = doc
                .path
                .clone()
                .filter(|_| number.is_none_or(|number| doc.buffer_number() == number))
            else {
                continue;
            };
            let probe = (doc.buffer_number(), doc.revision, path.clone());
            edits.push(editor.edit_buffer(index, |vim, _| {
                match vim.doc.check_external_change() {
                    Ok(None) => (),
                    Ok(Some(true)) => prompts.push(probe),
                    Ok(Some(false)) if vim.autoread() && !vim.doc.modified() => {
                        if let Err(error) = vim.doc.reload_file() {
                            warnings.push(format!("{}: {error}", display_path(&path)));
                        }
                    }
                    Ok(Some(false)) => prompts.push(probe),
                    Err(error) => warnings.push(format!("{}: {error}", display_path(&path))),
                }
                Action::None
            }));
        }
        for edit in edits {
            self.apply_edit(edit, window, cx);
        }
        self.set_status(warnings.join("  "));
        self.sync(window, cx);
        self.file_changes.conflict_queue = prompts.into_iter().map(|(number, _, _)| (scope, number)).collect();
        self.open_next_disk_conflict(window, cx);
    }

}
