//! Explicit live resources share observation while fixed comparison documents stay immutable.

use super::*;
use nanobug::filesystem::changes::FileObservation;

impl Workspace {
    /// Async decode completion may report a failure even when no new disk batch is available.
    pub(super) fn poll_file_resource_errors(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = self.file_change_resources(cx);
        if let Some((documents, error)) =
            crate::grid::windows::editor::take_markdown_resource_error(&paths, cx)
        {
            for target in self
                .file_change_targets()
                .into_iter()
                .filter(|target| documents.contains(&target.path))
            {
                self.queue_file_warning(
                    FileWarningOwner::Editor(target.project, target.number),
                    error.clone(),
                );
            }
        }
        let error = self.projects.iter_mut().find_map(|project| {
            project
                .take_file_resource_error()
                .map(|(number, error)| (project.plugin_scope, number, error))
        });
        if let Some((scope, number, error)) = error {
            self.queue_file_warning(FileWarningOwner::Editor(scope, number), error);
        }
    }

    /// Demand open file surfaces and selected picker previews; removed owners release their cached versions.
    pub(super) fn file_change_resources(&mut self, cx: &mut Context<Self>) -> Vec<PathBuf> {
        let mut paths = self.picker_file_interests();
        let documents: Vec<_> = self
            .projects
            .ordered()
            .flat_map(|project| {
                project
                    .session_buffer_entries()
                    .into_values()
                    .filter(|buffer| buffer.supports_file_view())
                    .filter_map(|buffer| buffer.vim.doc.path.clone())
                    .collect::<Vec<_>>()
            })
            .collect();
        paths.extend(crate::grid::windows::editor::markdown_dependencies(
            &documents,
            &self.file_changes.resource_owner,
            cx,
        ));
        paths.extend(self.projects.ordered().flat_map(|project| {
            project
                .session_buffer_entries()
                .into_values()
                .filter(|buffer| buffer.vim.doc.is_file_surface())
                .filter_map(|buffer| buffer.vim.doc.path.clone())
                .collect::<Vec<_>>()
        }));
        let mut paths: Vec<_> = paths
            .into_iter()
            .map(|path| normalized_path(&path))
            .collect();
        paths.sort();
        paths.dedup();
        self.file_changes
            .resources
            .retain(|path, _| paths.contains(path));
        paths
    }

    /// Publish changed versions through the resource owners, never through historical comparison panes.
    pub(super) fn apply_file_resource_changes(
        &mut self,
        observations: &[FileObservation],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let wanted = self.file_change_resources(cx);
        let mut changed = false;
        for observation in observations {
            if !wanted.contains(&observation.path) {
                continue;
            }
            let version = observation
                .result
                .as_ref()
                .map(|snapshot| snapshot.version)
                .map_err(Clone::clone);
            if self.file_changes.resources.get(&observation.path) == Some(&version) {
                continue;
            }
            self.file_changes
                .resources
                .insert(observation.path.clone(), version);
            for project in self.projects.iter_mut() {
                project.invalidate_file_resource(&observation.path);
            }
            crate::grid::windows::editor::invalidate_markdown_resource(&observation.path, cx);
            self.invalidate_picker_file(&observation.path, window, cx);
            changed = true;
        }
        changed
    }
}
