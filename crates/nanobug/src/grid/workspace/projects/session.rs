//! Local layout snapshots keyed by canonical project directory.

use super::{
    EditorPage, EditorSplits, EditorWindow, PageLayout, PaneId, Project, Workspace, WorkspaceTabs,
};
use crate::grid::{
    windows::{editor::EditorSnapshot, manager::ExplorerSnapshot},
    workspace::{editor_close::CloseTarget, plugins::PluginWindowsSnapshot},
};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, PromptLevel, Window};
use nanobug::filesystem::display_path;
use nanobug::{
    app_data, i18n,
    vim::{FileMarkSnapshot, FileMarks},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{BufReader, ErrorKind},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

/// Format understood by this editor build.
const FORMAT_VERSION: u32 = 1;
/// Collect changes to project layouts and view positions at most once per interval.
const SAVE_INTERVAL: Duration = Duration::from_secs(2);

/// A project's most recent layout and editor references, without document contents.
#[derive(PartialEq, Eq, Deserialize, Serialize)]
struct ProjectSnapshot {
    /// Session format version.
    version: u32,
    /// Tabpages in display order.
    pages: Vec<PageSnapshot>,
    /// Selected page and last visited page.
    active_page: usize,
    previous_page: Option<usize>,
    /// Editor snapshots keyed by the pane identities used in the split trees.
    editors: BTreeMap<PaneId, EditorSnapshot>,
    /// Project-wide Explorer navigation shared by all its pages.
    #[serde(default)]
    explorer: Option<ExplorerSnapshot>,
    /// Attached plugin window and plugin manager browsing state.
    #[serde(default)]
    plugin_windows: PluginWindowsSnapshot,
    /// Named uppercase marks belonging to this project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    file_marks: Vec<FileMarkSnapshot>,
}

/// Outer pane layout and editor split geometry for one project page.
#[derive(PartialEq, Eq, Deserialize, Serialize)]
struct PageSnapshot {
    /// Explorer position, visibility, sizing and focus.
    layout: PageLayout,
    /// Nested split structure and focused editor.
    splits: EditorSplits,
    /// Last bottom-terminal text height; older session files use adaptive sizing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    terminal_rows: Option<usize>,
}

/// Explicit Session exports carry their original root and retain exact Nanobug layout.
#[derive(Deserialize, Serialize)]
struct ExSessionSnapshot {
    root: PathBuf,
    standalone: bool,
    layout: ProjectSnapshot,
}

impl Project {
    /// Serialize this Session using the layout and editor-view format used by local restoration.
    pub(in crate::grid::workspace) fn ex_session_snapshot(&self) -> Result<String> {
        Ok(serde_json::to_string(&ExSessionSnapshot {
            root: self.root.clone(),
            standalone: self.manager.is_none(),
            layout: ProjectSnapshot::capture(self),
        })?)
    }
}

impl WorkspaceTabs {
    /// Restore one validated exported Session without replacing other project tabs.
    pub(in crate::grid::workspace) fn restore_ex_session(&mut self, text: &str) -> Result<()> {
        let snapshot: ExSessionSnapshot = serde_json::from_str(text)?;
        let root = snapshot.root.canonicalize()?;
        ensure!(
            root.is_dir(),
            "{}",
            i18n::format("ex.directory_missing", &[("path", &display_path(&root))])
        );
        let mut project = snapshot.layout.restore(root.clone())?;
        if snapshot.standalone {
            project.manager = None;
            project.trust_prompt = super::TrustPrompt::OnRequest;
        }
        let existing = if snapshot.standalone {
            project
                .editor
                .vim()
                .doc
                .path
                .as_deref()
                .and_then(|path| self.file_index(path))
        } else {
            self.project_index(&root)
        };
        let tab = if let Some(tab) = existing {
            let retained = self.project(tab);
            ensure!(
                retained.editors().all(|(_, editor)| !editor.modified())
                    && retained.detached_documents().all(|doc| !doc.modified()),
                "{}",
                i18n::text("ex.unsaved_buffers")
            );
            // A layout restore hides existing jobs without terminating or restarting their PTYs.
            project.terminal_buffers = std::mem::take(&mut self.project_mut(tab).terminal_buffers);
            self.tabs[tab].content = super::TabContent::Project(Box::new(project));
            tab
        } else {
            self.push(super::TabContent::Project(Box::new(project)))
        };
        self.activate(tab);
        Ok(())
    }
}

/// Highest processed request and last successful snapshot for a project.
#[derive(Default)]
struct SavedProject {
    /// Reject an older worker even when a newer write failed.
    generation: u64,
    /// Used to avoid rewriting an unchanged layout.
    snapshot: Option<ProjectSnapshot>,
}

/// Persistence and write ordering shared by background collection and final close.
#[derive(Default)]
pub(super) struct ProjectSessions {
    /// Disabled for isolated profiles and fixtures.
    directory: Option<PathBuf>,
    /// Monotonically increasing request number assigned on the UI thread.
    generation: u64,
    /// Serialize commit order and retain the last successfully written metadata.
    saved: Arc<Mutex<HashMap<PathBuf, SavedProject>>>,
}

/// An owned set of changes that can be written without accessing the workspace.
struct WriteBatch {
    /// Local destination for every snapshot in the batch.
    directory: PathBuf,
    /// Request order relative to other batches from the same window.
    generation: u64,
    /// Snapshot commit state shared with the closing path.
    saved: Arc<Mutex<HashMap<PathBuf, SavedProject>>>,
    /// Canonical project roots and the associated layout snapshots.
    projects: Vec<(PathBuf, ProjectSnapshot)>,
}

impl ProjectSnapshot {
    /// Capture every pane of `project`, including the live outer layout of the active page.
    fn capture(project: &Project) -> Self {
        let pages: Vec<_> = project
            .pages
            .iter()
            .enumerate()
            .map(|(index, page)| PageSnapshot {
                layout: if index == project.active_page {
                    project.page_layout()
                } else {
                    page.layout
                },
                splits: Self::persistent_splits(project, page),
                terminal_rows: page.terminal_rows,
            })
            .collect();
        let editors = pages
            .iter()
            .flat_map(|page| page.splits.ids())
            .map(|id| {
                (
                    id,
                    project
                        .editor_by_id(id)
                        .unwrap()
                        .snapshot_for_project(&project.root),
                )
            })
            .collect();
        Self {
            version: FORMAT_VERSION,
            active_page: project.active_page,
            previous_page: project.previous_page,
            pages,
            editors,
            explorer: project
                .manager
                .as_ref()
                .map(super::ManagerWindow::project_snapshot),
            plugin_windows: project.plugin_windows.clone(),
            file_marks: project.file_marks.snapshot(),
        }
    }

    /// Save the page's document windows and leave transient list and terminal panels closed.
    fn persistent_splits(project: &Project, page: &EditorPage) -> EditorSplits {
        let splits = &page.splits;
        let active = splits.active();
        let mut saved = splits.clone();
        let preferred = project
            .editor_by_id(active)
            .and_then(|editor| editor.buffer().list_owner().map(|(_, source)| source))
            .or(splits.previous())
            .unwrap_or(active);
        for id in splits.ids() {
            if project.editor_by_id(id).is_some_and(|editor| {
                editor.buffers().iter().all(|buffer| {
                    buffer.list_owner().is_some()
                        || page.terminal_panel.is_some_and(|panel| panel.pane == id)
                            && buffer.terminal().is_some()
                })
            }) {
                saved.focus(id);
                saved.close_active();
            }
        }
        saved.focus(if saved.ids().contains(&active) {
            active
        } else {
            preferred
        });
        saved
    }

    /// Rebuild a project rooted at `root` from disk, preserving valid panes when files are missing.
    fn restore(mut self, root: PathBuf) -> Result<Project> {
        ensure!(
            self.version == FORMAT_VERSION,
            "Unsupported project Session version"
        );
        ensure!(
            self.active_page < self.pages.len(),
            "Invalid active Session page"
        );
        ensure!(
            self.pages.iter().all(|page| page.splits.validate_session()),
            "Invalid Session split layout"
        );
        let next_pane = self
            .editors
            .last_key_value()
            .and_then(|(&id, _)| id.checked_add(1))
            .filter(|&id| id < usize::MAX)
            .context("Invalid Session editor IDs")?;
        let active = self.pages[self.active_page].splits.active();
        let mut skipped = 0;
        let mut editors = HashMap::new();
        for pane in self.pages.iter().flat_map(|page| page.splits.ids()) {
            let snapshot = self
                .editors
                .remove(&pane)
                .context("Missing or repeated Session pane")?;
            let (editor, missing) = EditorWindow::restore_project_snapshot(snapshot, &root);
            skipped += missing;
            editors.insert(pane, editor);
        }
        ensure!(self.editors.is_empty(), "Session has unplaced panes");
        let editor = editors
            .remove(&active)
            .context("Missing active Session editor")?;
        let mut manager = super::ManagerWindow::new(root.clone());
        if let Some(explorer) = self.explorer {
            manager.restore_project_snapshot(explorer);
        }
        let mut project = Project::with_editor(root, editor, Some(manager), String::new());
        project.plugin_windows = self.plugin_windows;
        project.pages = self
            .pages
            .into_iter()
            .map(|page| EditorPage {
                identity: Default::default(),
                script_scope: Default::default(),
                layout: page.layout,
                splits: page.splits,
                editor_zoomed: false,
                preview: None,
                terminal_panel: None,
                terminal_rows: page.terminal_rows,
                directory: Default::default(),
            })
            .collect();
        project.active_page = self.active_page;
        project.previous_page = self
            .previous_page
            .filter(|&index| index < project.pages.len() && index != project.active_page);
        project.next_pane = next_pane;
        project.inactive_editors = editors;
        project.join_restored_buffers();
        project.install_file_marks(FileMarks::restore(self.file_marks));
        project.restore_page_layout();
        if skipped > 0 {
            project.status = i18n::format("project_session.skipped_files", &[("count", &skipped)]);
        }
        Ok(project)
    }
}

impl ProjectSessions {
    /// Enable Session persistence only for a normal editor profile.
    pub(super) fn for_profile(enabled: bool) -> Self {
        Self {
            directory: enabled
                .then(app_data::project_sessions_directory)
                .transpose()
                .unwrap_or_else(|error| {
                    eprintln!("{error:#}");
                    None
                }),
            ..Self::default()
        }
    }

    /// Restore `root` from the most recent Session and focus an explicitly requested `file`.
    /// Fall back to normal project opening when the Session is absent or invalid.
    pub(super) fn open(&self, root: PathBuf, file: Option<PathBuf>) -> Project {
        let Some(directory) = &self.directory else {
            return Project::new(root, file);
        };
        let path = session_path(directory, &root);
        let mut project = match read_snapshot(&path).and_then(|snapshot| {
            snapshot
                .map(|snapshot| snapshot.restore(root.clone()))
                .transpose()
        }) {
            Ok(Some(project)) => project,
            Ok(None) => return Project::new(root, file),
            Err(error) => {
                eprintln!("{}: {error:#}", display_path(&path));
                let mut project = Project::new(root, file);
                project.status = i18n::text("project_session.restore_failed").into();
                return project;
            }
        };
        if let Some(file) = file {
            if let Err(error) = project.open_editor_file(file, 0.) {
                project.status = format!("{error:#}");
            } else {
                project.focus_pane(super::Focus::Editor);
                project.plugin_windows.focus_editor();
                if project.hidden_pane == Some(super::Focus::Editor) {
                    project.hidden_pane = None;
                }
            }
        }
        project
    }
}

impl WorkspaceTabs {
    /// Use a temporary on-disk Session store in a native integration test.
    #[cfg(all(test, windows))]
    pub(in crate::grid::workspace) fn use_project_session_store(&mut self, directory: PathBuf) {
        self.sessions.directory = Some(directory);
    }

    /// Capture the directory projects in a close `target`, or all of them for an autosave.
    fn session_batch(&mut self, target: Option<CloseTarget>) -> Option<WriteBatch> {
        let directory = self.sessions.directory.clone()?;
        let projects = self
            .indexed()
            .filter(|(index, project)| {
                project.manager.is_some()
                    && (!target.is_some_and(CloseTarget::closes_selected_tab)
                        || *index == self.selected)
            })
            .map(|(_, project)| (project.root.clone(), ProjectSnapshot::capture(project)))
            .collect::<Vec<_>>();
        if projects.is_empty() {
            return None;
        }
        self.sessions.generation += 1;
        Some(WriteBatch {
            directory,
            generation: self.sessions.generation,
            saved: Arc::clone(&self.sessions.saved),
            projects,
        })
    }
}

impl Workspace {
    /// Coalesce view changes and persist them off the UI thread until the workspace closes.
    pub(in crate::grid::workspace) fn start_project_sessions(
        projects: &WorkspaceTabs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if projects.sessions.directory.is_none() {
            return;
        }
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |weak, cx| {
            loop {
                executor.timer(SAVE_INTERVAL).await;
                let Ok(Ok(batch)) = cx.update(|_, cx| {
                    weak.update(cx, |workspace, _| {
                        if workspace.editor_close.is_some() {
                            return None;
                        }
                        workspace.remember_project_plugin_windows();
                        workspace.projects.session_batch(None)
                    })
                }) else {
                    break;
                };
                let Some(batch) = batch else { continue };
                let failed = executor.spawn(async move { batch.write() }).await;
                if !failed.is_empty() {
                    let _ = cx.update(|window, cx| {
                        weak.update(cx, |workspace, cx| {
                            if workspace
                                .projects
                                .active_project()
                                .is_some_and(|project| failed.contains(&project.root))
                            {
                                workspace
                                    .set_status(i18n::text("project_session.save_failed").into());
                                workspace.sync(window, cx);
                            }
                        })
                    });
                }
            }
        })
        .detach();
    }

    /// Flush the projects affected by a confirmed close `target` before dropping them.
    pub(in crate::grid::workspace) fn save_closing_project_sessions(
        &mut self,
        target: CloseTarget,
    ) -> bool {
        self.remember_project_plugin_windows();
        self.projects
            .session_batch(Some(target))
            .is_none_or(|batch| batch.write().is_empty())
    }

    /// Acknowledge a failed Session write, then finish the already confirmed `target` close.
    pub(in crate::grid::workspace) fn warn_project_session_close(
        &mut self,
        target: CloseTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let finish = self.session_close_response(target);
        cx.spawn_in(window, async move |weak, cx| {
            let Ok(answer) = cx.update(|window, cx| {
                window.prompt(
                    PromptLevel::Warning,
                    i18n::text("project_session.save_failed"),
                    None,
                    &[i18n::text("project_session.close")],
                    cx,
                )
            }) else {
                return;
            };
            let accepted = answer.await.ok() == Some(0);
            let _ = cx.update(|window, cx| {
                weak.update(cx, |workspace, cx| {
                    finish(workspace, accepted, window, cx);
                })
            });
        })
        .detach();
    }
}

impl WriteBatch {
    /// Publish snapshots in request order and return the project roots that failed to save.
    fn write(self) -> Vec<PathBuf> {
        let mut failures = Vec::new();
        for (root, snapshot) in self.projects {
            let mut saved = self.saved.lock().expect("project Session writer");
            let project = saved.entry(root.clone()).or_default();
            if self.generation < project.generation {
                continue;
            }
            project.generation = self.generation;
            if project.snapshot.as_ref() == Some(&snapshot) {
                continue;
            }
            let path = session_path(&self.directory, &root);
            match write_snapshot(&path, &snapshot) {
                Ok(()) => project.snapshot = Some(snapshot),
                Err(error) => {
                    eprintln!("{}: {error:#}", display_path(&path));
                    failures.push(root);
                }
            }
        }
        failures
    }
}

/// Resolve the file in `directory` belonging to canonical project `root`.
fn session_path(directory: &Path, root: &Path) -> PathBuf {
    let key = Sha256::digest(root.as_os_str().as_encoded_bytes());
    directory.join(format!("{key:x}.json"))
}

/// Decode a snapshot at `path`, treating the absence of a previous Session as normal.
fn read_snapshot(path: &Path) -> Result<Option<ProjectSnapshot>> {
    match File::open(path) {
        Ok(file) => Ok(Some(serde_json::from_reader(BufReader::new(file))?)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Atomically replace the snapshot at `path` after the new metadata reaches disk.
fn write_snapshot(path: &Path, snapshot: &ProjectSnapshot) -> Result<()> {
    let directory = path
        .parent()
        .context("Project Session has no parent directory")?;
    std::fs::create_dir_all(directory)?;
    let mut staged = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(staged.as_file_mut(), snapshot)?;
    staged.as_file().sync_all()?;
    staged.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests;
