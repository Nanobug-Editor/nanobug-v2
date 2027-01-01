//! Save only the owning project's repository documents before its explicit native tool.
use super::*;
use crate::grid::workspace::file_commands::{SAVE, SaveArgs, SaveScope};
use nanobug::commands::{Call, CommandResult, Failure, Origin, Target};

impl Workspace {
    /// Consume each new request once, retaining the original tool grant until the last write.
    pub(super) fn prepare_repository_tools(
        &mut self,
        previous: &nanobug::plugins::session::View,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let pending: Vec<_> = self
            .plugins
            .view
            .repository_tools
            .iter()
            .filter(|(id, _)| !previous.repository_tools.contains_key(id))
            .map(|(id, request)| (*id, request.project))
            .collect();
        for (id, scope) in pending {
            let call = Call::background([SAVE.id.to_owned(), repository_permission(id)])
                .with_target(Target {
                    project: Some(scope),
                    ..Default::default()
                });
            let save = self.invoke_command(
                SAVE,
                SaveArgs {
                    scope: SaveScope::Repository,
                    ..Default::default()
                },
                call,
                window,
                cx,
            );
            cx.spawn_in(window, async move |ws, cx| {
                let result = save.wait().await.map_err(|error| error.to_string());
                let _ = cx.update(|_, cx| {
                    ws.update(cx, |ws, _| {
                        ws.sync_plugin_projects();
                        if let Some(session) = &ws.plugins.session {
                            let _ = session.send(Action::RepositorySaved(id, result));
                        }
                    })
                });
            })
            .detach();
        }
    }

    /// Resolve the one-shot grant from the current Session, never from a path supplied by a guest.
    pub(in crate::grid::workspace) fn authorized_repository(
        &self,
        call: &Call,
    ) -> CommandResult<std::path::PathBuf> {
        let deny = || Failure::denied("repository_save_denied");
        if !matches!(call.origin(), Origin::Background) {
            return Err(deny());
        }
        let view = self.plugins.session.as_ref().ok_or_else(deny)?.view();
        let (_, tool) = view
            .repository_tools
            .iter()
            .find(|(id, tool)| {
                Some(tool.project) == call.target().project
                    && call.permits(&repository_permission(**id))
                    && tool.is_current(&view)
            })
            .ok_or_else(deny)?;
        Ok(tool.root.clone())
    }
}

fn repository_permission(id: u64) -> String {
    format!("file.save.repository.{id}")
}

#[cfg(test)]
mod tests {
    use crate::grid::workspace::projects::WorkspaceTabs;
    use std::path::Path;

    fn save_documents(projects: &mut WorkspaceTabs, scope: u64, root: &Path) -> anyhow::Result<()> {
        projects
            .project_by_scope_mut(scope)
            .unwrap()
            .refresh_shared_documents();
        for target in projects.save_targets(Some(scope), Some(&root.canonicalize()?))? {
            projects.write_document(&target, None, false, false, false)?;
        }
        Ok(())
    }
    #[test]
    fn save_barrier_materializes_unrendered_comparison_edits() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("file.txt");
        std::fs::write(&path, "before\n").unwrap();
        let mut projects = WorkspaceTabs::new(vec![directory.path().to_path_buf()]);
        let mut comparison = projects.project_mut(0).comparison_document(&path).unwrap();
        comparison.replace(0..6, "after", true);
        let scope = projects.project(0).plugin_scope;
        save_documents(&mut projects, scope, directory.path()).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "after\n");
    }
    #[test]
    fn save_barrier_saves_only_owning_repository_and_rejects_disk_conflict() {
        let directory = tempfile::tempdir().unwrap();
        let roots: Vec<_> = ["one", "two"]
            .iter()
            .map(|name| {
                let root = directory.path().join(name);
                std::fs::create_dir(&root).unwrap();
                std::fs::write(root.join("file.txt"), "original\n").unwrap();
                root
            })
            .collect();
        let mut projects = WorkspaceTabs::new(roots.clone());
        for (index, root) in roots.iter().enumerate() {
            let project = projects.project_mut(index);
            project.editor.open(root.join("file.txt"), 0.).unwrap();
            project.editor.edit(|vim, register| {
                vim.text("i!", register);
                vim.key("Escape", register)
            });
        }
        let scope = projects.project(0).plugin_scope;
        save_documents(&mut projects, scope, &roots[0]).unwrap();
        assert_eq!(
            std::fs::read_to_string(roots[0].join("file.txt")).unwrap(),
            "!original\n"
        );
        assert_eq!(
            std::fs::read_to_string(roots[1].join("file.txt")).unwrap(),
            "original\n"
        );
        assert!(projects.project(1).editor.modified());
        projects.project_mut(0).editor.edit(|vim, register| {
            vim.text("i?", register);
            vim.key("Escape", register)
        });
        std::fs::write(roots[0].join("file.txt"), "external replacement\n").unwrap();
        assert!(save_documents(&mut projects, scope, &roots[0]).is_err());
        assert_eq!(
            std::fs::read_to_string(roots[0].join("file.txt")).unwrap(),
            "external replacement\n"
        );
        assert!(projects.project(0).editor.modified());
    }
}
