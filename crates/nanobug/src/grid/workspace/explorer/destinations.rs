//! Project layout commands with an Explorer source use only this view's live selection.
//! A menu checks its captured paths and identities first. No command accepts a raw shell string.
use super::{
    super::{layout::Focus, projects::SplitDocument},
    Workspace,
};
use nanobug::commands::{CommandResult, Execution, Failure, FocusTarget, Invocation, Ui};
use std::path::PathBuf;

impl Workspace {
    pub(in crate::grid::workspace) fn explorer_destination(
        &self,
        req: &Invocation,
        root: bool,
    ) -> CommandResult<PathBuf> {
        let project = self
            .projects
            .active_project()
            .filter(|p| Some(p.plugin_scope) == req.target.project && p.focus == Focus::Manager)
            .ok_or_else(|| Failure::unavailable("inactive_target"))?;
        if req
            .target
            .focus
            .is_some_and(|focus| focus != FocusTarget::Manager)
            || self.modal_open()
            || self.plugins.owns_input()
        {
            return Err(Failure::unavailable("inactive_focus"));
        }
        let tree = project
            .manager
            .as_ref()
            .ok_or_else(|| Failure::unavailable("explorer_unavailable"))?
            .tree();
        if req.id == "terminal.open_in" {
            return Ok(if root {
                project.root.clone()
            } else {
                tree.directory().to_owned()
            });
        }
        let entry = tree
            .entries
            .get(tree.selected)
            .filter(|entry| {
                !entry.directory
                    && (tree.marked.is_empty()
                        || (tree.marked.len() == 1 && tree.marked.contains(&entry.path)))
            })
            .ok_or_else(|| Failure::unavailable("no_selection"))?;
        Ok(entry.path.clone())
    }

    pub(in crate::grid::workspace) fn open_explorer_destination(
        &mut self,
        req: &Invocation,
        root: bool,
        ui: Ui<'_, '_, Self>,
    ) -> Execution<()> {
        let (window, cx) = (ui.window, ui.cx);
        let path = match self.explorer_destination(req, root) {
            Ok(path) => path,
            Err(error) => return Execution::failure(error),
        };
        let terminal = req.id == "terminal.open_in";
        if (terminal && !path.is_dir()) || (!terminal && !path.is_file()) {
            return Execution::failure(Failure::unavailable("stale_path"));
        }
        let reveal_editor = self.projects.active().hidden_pane == Some(Focus::Editor);
        if reveal_editor {
            self.projects.active_mut().hidden_pane = None;
            self.update_layout(window, cx);
        }
        if terminal {
            self.open_terminal_in(path, None, window, cx);
        } else {
            self.open_editor_split_at(
                req.id == "workspace.split_horizontal",
                false,
                SplitDocument::File(path, None),
                None,
                window,
                cx,
            );
        }
        let opened = self.projects.active_project().is_some_and(|p| {
            Some(p.plugin_scope) == req.target.project && p.focus == Focus::Editor
        });
        if reveal_editor
            && !opened
            && let Some(project) = self
                .projects
                .active_project_mut()
                .filter(|p| Some(p.plugin_scope) == req.target.project)
        {
            project.hidden_pane = Some(Focus::Editor);
        }
        self.sync(window, cx);
        if opened {
            Execution::success(())
        } else {
            Execution::failure(Failure::failed("open_failed"))
        }
    }
}
