//! Request syntax for the visible README without opening an editor document or starting an LSP.
use super::Workspace;
use gpui::{Context, Task, Window};
use nanobug::plugins::{
    package::Installed,
    session::{ConfigScope, ConfigView, DocumentSyntax},
};
use nanobug_plugin_sdk::{
    DocumentSnapshot,
    syntax::{SyntaxRequest, SyntaxResponse, SyntaxStatus},
};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

const PREVIEW_PATH: &str = "__nanobug_readme.md";

/// Provider changes can recolor the same README without changing its contents.
struct Source {
    markdown: Arc<str>,
    project: Option<u64>,
    installed: Arc<Vec<Installed>>,
    configurations: Arc<BTreeMap<ConfigScope, ConfigView>>,
    profile: Option<String>,
}

impl Source {
    fn matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.markdown, &other.markdown)
            && self.project == other.project
            && Arc::ptr_eq(&self.installed, &other.installed)
            && Arc::ptr_eq(&self.configurations, &other.configurations)
            && self.profile == other.profile
    }
}

struct Job {
    source: Source,
    colors: Option<Arc<DocumentSyntax>>,
    // Replacing the job drops the receiver and cancels queued work. A completed job also
    // prevents unrelated UI updates from resubmitting the same document.
    _task: Task<()>,
}

#[derive(Default)]
pub(super) struct State {
    generation: u64,
    job: Option<Job>,
}

impl State {
    pub(super) fn colors(&self) -> Option<(&Arc<str>, &Arc<DocumentSyntax>)> {
        let job = self.job.as_ref()?;
        Some((&job.source.markdown, job.colors.as_ref()?))
    }
}

impl Workspace {
    fn readme_source(&self) -> Option<Source> {
        let ui = &self.plugins;
        if !ui.open || ui.session.is_none() {
            return None;
        }
        let markdown = self
            .plugin_manager_view()
            .readme_syntax_source(self.plugin_manager_area())?;
        Some(Source {
            markdown,
            project: ui.active,
            installed: ui.view.installed.clone(),
            configurations: ui.view.configurations.clone(),
            profile: ui
                .active
                .and_then(|id| ui.profile_overrides.get(&id))
                .cloned(),
        })
    }

    /// Send the Markdown as a whole so fence matching and UTF-8 offsets stay identical
    /// to the editor preview, including when several languages share a document.
    fn readme_receiver(&self, opening: u64) -> Option<async_channel::Receiver<SyntaxResponse>> {
        let ui = &self.plugins;
        let state = &ui.readme_syntax;
        if state.generation != opening {
            return None;
        }
        let source = &state.job.as_ref()?.source;
        let (sender, receiver) = async_channel::bounded(1);
        let request = SyntaxRequest {
            document: DocumentSnapshot {
                path: Some(PREVIEW_PATH.into()),
                opening,
                revision: 0,
                text: source.markdown.to_string(),
            },
            filetype: Some("markdown".into()),
        };
        ui.session
            .as_ref()?
            .highlight_syntax(source.project, request, sender)
            .ok()?;
        Some(receiver)
    }

    fn apply_readme_syntax(
        &mut self,
        response: SyntaxResponse,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.readme_source() else {
            return;
        };
        let state = &mut self.plugins.readme_syntax;
        let Some(job) = state.job.as_mut() else {
            return;
        };
        if state.generation != response.opening || !job.source.matches(&current) {
            return;
        }
        job.colors = Some(Arc::new(DocumentSyntax {
            grammar: None,
            path: PREVIEW_PATH.into(),
            version: (response.opening, response.revision),
            highlights: response.highlights,
        }));
        self.advance_plugin_list(window, cx);
        cx.notify();
    }

    pub(in crate::grid::workspace) fn sync_readme_syntax(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.readme_source() else {
            self.plugins.readme_syntax.job = None;
            return;
        };
        let state = &mut self.plugins.readme_syntax;
        if state
            .job
            .as_ref()
            .is_some_and(|job| job.source.matches(&source))
        {
            return;
        }
        state.generation = state.generation.wrapping_add(1);
        let opening = state.generation;
        let task = cx.spawn_in(window, async move |view, cx| {
            let mut delay = Duration::from_millis(100);
            let mut failures = 0;
            loop {
                let receiver = view
                    .update(cx, |workspace, _| workspace.readme_receiver(opening))
                    .ok()
                    .flatten();
                let Some(receiver) = receiver else { return };
                let Ok(response) = receiver.recv().await else {
                    return;
                };
                if (response.opening, response.revision) != (opening, 0) {
                    return;
                }
                match response.status {
                    SyntaxStatus::Busy => {}
                    SyntaxStatus::Failed if failures < 2 => failures += 1,
                    SyntaxStatus::Ready => {
                        let _ = cx.update(|window, cx| {
                            view.update(cx, |workspace, cx| {
                                workspace.apply_readme_syntax(response, window, cx);
                            })
                        });
                        return;
                    }
                    _ => return,
                }
                cx.background_executor().timer(delay).await;
                delay = (delay * 2).min(Duration::from_secs(2));
            }
        });
        state.job = Some(Job {
            source,
            colors: None,
            _task: task,
        });
    }
}
