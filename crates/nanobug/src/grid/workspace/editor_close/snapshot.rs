//! Validate labels and versions across a native picker or a delayed formatter.
use super::*;
use nanobug::commands::Target;

#[derive(PartialEq, Eq)]
struct Label {
    target: Target,
    path: Option<PathBuf>,
    active: bool,
    pinned: bool,
}

#[derive(PartialEq, Eq)]
pub(super) struct Snapshot {
    selected: usize,
    projects: Vec<(usize, u64, usize, usize)>,
    labels: Vec<Label>,
}

impl PendingBuffer {
    pub(super) fn target(self, projects: &WorkspaceTabs) -> Target {
        let project = projects.project(self.tab);
        let (pane, buffer) = match self.location {
            PendingLocation::Pane(id, index) => (
                Some(id),
                &project.editor_by_id(id).unwrap().buffers()[index],
            ),
            PendingLocation::Detached(number) => (None, project.session_buffer(number).unwrap()),
        };
        let doc = &buffer.vim.doc;
        Target {
            project: Some(project.plugin_scope),
            pane,
            buffer: Some(buffer.id),
            buffer_number: Some(doc.buffer_number()),
            opening: Some(doc.opening),
            revision: Some(doc.revision),
            save_generation: Some(doc.save_generation()),
            ..Default::default()
        }
    }
}

impl Snapshot {
    pub(super) fn capture(tabs: &WorkspaceTabs) -> Self {
        let mut projects = Vec::new();
        let mut labels = Vec::new();
        for (tab, project) in tabs.indexed() {
            projects.push((
                tab,
                project.plugin_scope,
                project.active_page(),
                project.active_editor_id(),
            ));
            for (pane, editor) in project.editors() {
                for (index, buffer) in editor.buffers().iter().enumerate() {
                    labels.push(Label {
                        target: PendingBuffer::pane(tab, pane, index).target(tabs),
                        path: buffer.vim.doc.path.clone(),
                        active: index == editor.active_index(),
                        pinned: buffer.pinned(),
                    });
                }
            }
            for doc in project.detached_documents() {
                let buffer = PendingBuffer {
                    tab,
                    location: PendingLocation::Detached(doc.buffer_number()),
                };
                labels.push(Label {
                    target: buffer.target(tabs),
                    path: doc.path.clone(),
                    active: false,
                    pinned: false,
                });
            }
        }
        Self {
            selected: tabs.selected,
            projects,
            labels,
        }
    }

    /// A save may update one shared document. Any other change invalidates the remaining
    /// decisions, including deferred discards, before any index can be dereferenced.
    pub(super) fn accepts_write(&self, after: &Self, original: &Target) -> bool {
        self.selected == after.selected
            && self.projects == after.projects
            && self.labels.len() == after.labels.len()
            && self
                .labels
                .iter()
                .zip(&after.labels)
                .all(|(before, after)| {
                    let target = &before.target;
                    if target.project != original.project
                        || target.buffer_number != original.buffer_number
                    {
                        return before == after;
                    }
                    target.pane == after.target.pane
                        && target.project == after.target.project
                        && target.buffer == after.target.buffer
                        && target.buffer_number == after.target.buffer_number
                        && target.opening == after.target.opening
                        && before.active == after.active
                        && before.pinned == after.pinned
                })
    }
}
