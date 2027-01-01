//! One active comparison and at most one newest snapshot per visible group; no UI-thread diff work.
use super::*;
use std::sync::mpsc::{Receiver, TryRecvError};

pub(super) type Versions = [(u64, u64); 2];
pub(super) struct Job {
    pub name: String,
    pub columns: [String; 2],
    pub versions: Versions,
    pub texts: [std::sync::Arc<nanobug::document::DocumentContent>; 2],
}
pub(super) struct Completed {
    pub name: String,
    pub columns: [String; 2],
    pub versions: Versions,
    pub changes: Vec<nanobug_comparison::ComparisonSpan>,
    pub views: [nanobug_plugin_sdk::panel::TextPresentation; 2],
}

struct RunningComparison {
    name: String,
    versions: Versions,
    receiver: Receiver<Result<Completed, String>>,
    cancel: nanobug::comparison_service::Cancellation,
}

#[derive(Default)]
pub(super) struct Worker {
    active: Option<RunningComparison>,
    queued: BTreeMap<String, Job>,
    pub started: u64,
    error: Option<String>,
}

impl Worker {
    pub fn contains(&self, name: &str, versions: Versions) -> bool {
        self.queued
            .get(name)
            .is_some_and(|job| job.versions == versions)
            || self
                .active
                .as_ref()
                .is_some_and(|job| job.name == name && job.versions == versions)
    }
    pub fn busy(&self) -> bool {
        self.active.is_some() || !self.queued.is_empty()
    }
    pub fn has_group(&self, name: &str) -> bool {
        self.queued.contains_key(name) || self.active.as_ref().is_some_and(|job| job.name == name)
    }
    pub fn queue(&mut self, job: Job) {
        if let Some(active) = &self.active
            && active.name == job.name
            && active.versions != job.versions
        {
            active.cancel.cancel();
        }
        self.queued.insert(job.name.clone(), job);
        self.start();
    }
    fn start(&mut self) {
        if self.active.is_some() {
            return;
        }
        let Some((_, job)) = self.queued.pop_first() else {
            return;
        };
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let (name, versions) = (job.name.clone(), job.versions);
        let cancel = nanobug::comparison_service::Cancellation::default();
        let worker_cancel = cancel.clone();
        match std::thread::Builder::new()
            .name("native-comparison".into())
            .spawn(move || {
                let result = nanobug::comparison_service::prepare(job.texts, &worker_cancel).map(
                    |comparison| {
                        let mut views = nanobug_plugin_sdk::comparison::compact_presentations(
                            &comparison.alignment,
                            &job.name,
                        );
                        for view in &mut views {
                            view.host_compare = true;
                        }
                        Completed {
                            name: job.name,
                            columns: job.columns,
                            versions: job.versions,
                            changes: super::hunks::blocks(&comparison.alignment),
                            views,
                        }
                    },
                );
                let _ = sender.send(result);
            }) {
            Ok(_) => {
                self.active = Some(RunningComparison {
                    name,
                    versions,
                    receiver,
                    cancel,
                });
                self.started += 1;
            }
            Err(error) => self.error = Some(format!("无法重算差异：{error}")),
        }
    }
    pub fn poll(&mut self) -> Option<Completed> {
        let result = match self.active.as_ref() {
            Some(active) => active.receiver.try_recv(),
            None => {
                self.start();
                return None;
            }
        };
        match result {
            Ok(result) => {
                let cancelled = self
                    .active
                    .as_ref()
                    .is_some_and(|job| job.cancel.cancelled());
                self.active = None;
                self.start();
                match result {
                    Ok(result) if !cancelled => Some(result),
                    Err(error) if !cancelled => {
                        self.error = Some(error);
                        None
                    }
                    _ => None,
                }
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.error = Some("差异重算线程已意外退出。".into());
                self.active = None;
                self.start();
                None
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(active) = &self.active {
            active.cancel.cancel();
        }
    }
}

impl NativePanel {
    /// Accept only the exact pair still displayed; a late old result cannot change rows or arrows.
    pub(super) fn collect_comparisons(&mut self) {
        let completed = self.comparisons.poll();
        if let Some(error) = self.comparisons.error.take() {
            self.error = Some(error);
        }
        let Some(completed) = completed else {
            return;
        };
        for id in &completed.columns {
            if let Some(editor) = self.panes.get_mut(id).and_then(|pane| pane.editor.as_mut()) {
                editor.refresh_shared_documents();
            }
        }
        if completed.columns.iter().enumerate().any(|(index,id)|{
            !self.frame.panes.iter().any(|pane|pane.id==*id && matches!(&pane.content,Content::Text{document} if document.presentation.scroll_group.as_deref()==Some(completed.name.as_str())))
            || self.panes.get(id).and_then(|state|state.editor.as_ref()).is_none_or(|editor|(editor.vim().doc.opening,editor.vim().doc.revision)!=completed.versions[index])
        }){return;}
        let name = completed.name;
        self.hunks.insert(
            name.clone(),
            super::hunks::Group {
                columns: completed.columns.clone(),
                versions: completed.versions,
                changes: completed.changes,
            },
        );
        for (id, mut view) in completed.columns.into_iter().zip(completed.views) {
            let Some(pane) = self.frame.panes.iter_mut().find(|pane| pane.id == id) else {
                continue;
            };
            let Content::Text { document } = &mut pane.content else {
                continue;
            };
            view.gutter = document.presentation.gutter;
            view.unchanged_folding = document.presentation.unchanged_folding.clone();
            view.annotations = document.presentation.annotations.clone();
            document.presentation = view.clone();
            if let Some(editor) = self
                .panes
                .get_mut(&id)
                .and_then(|state| state.editor.as_mut())
            {
                editor.set_native_presentation(view);
            }
        }
        self.fold_groups.remove(&name);
        self.refresh_comparison_folding();
    }

    #[cfg(test)]
    pub(super) fn finish_comparisons(&mut self) {
        let start = std::time::Instant::now();
        while self.comparisons.busy() {
            self.collect_comparisons();
            assert!(start.elapsed().as_secs() < 10, "comparison worker timeout");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug_plugin_sdk::{
        comparison::{ComparisonPane, two_way},
        panel::TextDocument,
    };

    #[test]
    fn live_large_comparison_coalesces_edits_keeps_folds_and_never_rediffs_wheels() {
        let source = (0..20_000)
            .map(|line| format!("line {line} 中文\n"))
            .collect::<String>();
        let mut peer = Document::new(&source);
        let mut view = two_way(
            ComparisonPane::new(
                "local",
                "Local",
                TextDocument {
                    id: "shared".into(),
                    binding: Some(7),
                    ..Default::default()
                },
            ),
            ComparisonPane::new(
                "old",
                "Old",
                TextDocument {
                    id: "old".into(),
                    text: source.clone(),
                    read_only: true,
                    ..Default::default()
                },
            ),
            &[],
            "live",
        )
        .with_unchanged_folding("Alt+z", 3);
        if let Content::Text { document } = &mut view.panes[0].content {
            document.presentation.gutter = nanobug_plugin_sdk::panel::GutterSide::Left;
        }
        let frame = Panel {
            id: "test".into(),
            focus: Some("local".into()),
            layout: view.layout,
            panes: view.panes,
            ..Default::default()
        };
        frame.validate().unwrap();
        let mut native = NativePanel::new(&frame, 1, "");
        native.layout(Rect {
            w: 120,
            h: 40,
            ..Default::default()
        });
        native.bind_document("local", 7, Some(peer.shared_view()));
        let start = std::time::Instant::now();
        for index in 0..50 {
            peer.replace(0..0, &format!("edit {index}\n"), true);
            native.refresh_bound_document("local");
        }
        let queued = start.elapsed();
        native.finish_comparisons();
        assert!(
            native.comparisons.started <= 2,
            "only active + latest queued"
        );
        assert_eq!(native.hunks["live"].versions[0].1, peer.revision);
        assert!(
            matches!(&native.frame.panes[0].content, Content::Text { document }
            if document.presentation.gutter == nanobug_plugin_sdk::panel::GutterSide::Left)
        );
        assert!(
            !native.panes["local"]
                .editor
                .as_ref()
                .unwrap()
                .vim()
                .doc
                .hidden_rows()
                .is_empty()
        );
        let spacing = TextSpacing::new(
            std::sync::Arc::new(gpui::NoopTextSystem::new()),
            gpui::FontId(0),
            16.,
            9.,
        );
        let started = native.comparisons.started;
        let start = std::time::Instant::now();
        for frame in 0..120 {
            native.advance(
                &spacing,
                ScrollInput::Position(if frame % 2 == 0 { 10 } else { 1 }),
                ScrollInput::Advance,
                frame as f64 / 60.,
            );
        }
        let scrolling = start.elapsed();
        assert_eq!(native.comparisons.started, started);
        native.key(
            &Keystroke::parse("alt-z").unwrap(),
            &spacing,
            Path::new("."),
            3.,
        );
        assert!(
            native.panes["local"]
                .editor
                .as_ref()
                .unwrap()
                .vim()
                .doc
                .hidden_rows()
                .is_empty()
        );
        native.key(
            &Keystroke::parse("alt-z").unwrap(),
            &spacing,
            Path::new("."),
            3.1,
        );
        assert!(
            !native.panes["local"]
                .editor
                .as_ref()
                .unwrap()
                .vim()
                .doc
                .hidden_rows()
                .is_empty()
        );
        eprintln!(
            "50 coalesced edits {queued:?}; 120 reverse-scroll frames {scrolling:?}; worker starts {started}"
        );
    }
}
