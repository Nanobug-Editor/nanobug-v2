//! Coalesce rapid selection changes. No native view or editor buffer is sent to a worker.
use super::{
    HistoryWindow, Workspace,
    actions::{checked_text, disk_bytes, same_path},
    restore::Disk,
};
use crate::grid::windows::file_history::{Comparison, Query, Snapshot};
use anyhow::Result;
use gpui::{Context, Window};
use nanobug::animation::scroll::ScrollInput;
use nanobug::commands::{Call, Completion, Failure};
use nanobug::file_history::{HistoryEntry, HistorySource};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};

pub(super) enum Index {
    Open,
    Refresh,
    /// Keep the list usable while fetching changes made by this workspace.
    Update,
    Explorer,
    Focus(Box<HistoryEntry>),
}

pub(super) enum Loaded {
    Index {
        entries: Vec<HistoryEntry>,
        focus: Option<PathBuf>,
    },
    Detail(Box<(HistoryEntry, Snapshot, Disk)>),
}

type Job = Box<dyn FnOnce() + Send>;
type Reply = async_channel::Receiver<Result<Loaded>>;

#[derive(Default)]
pub(super) struct Reads {
    jobs: Option<async_channel::Sender<Job>>,
    pub(super) pending: Option<Reply>,
    pub(super) completion: Option<Completion<Value>>,
    index_generation: Option<u64>,
    received_generation: u64,
}

impl Reads {
    pub(super) fn cancel(&mut self) {
        self.index_generation = None;
        if let Some(reply) = self.completion.take() {
            reply.finish(Err(Failure::cancelled()));
        }
        if let Some(pending) = self.pending.take() {
            pending.close();
        }
    }

    /// Two ongoing reads allow a new project to overtake a slow old one. Only the newest
    /// queued selection survives an input burst, even when the store is exclusively locked.
    fn schedule(
        &mut self,
        cx: &Context<Workspace>,
        job: impl FnOnce(&async_channel::Sender<Result<Loaded>>) -> Result<Loaded> + Send + 'static,
    ) -> Reply {
        self.cancel();
        let jobs = self.jobs.get_or_insert_with(|| {
            let (tx, rx) = async_channel::bounded::<Job>(1);
            for worker in [rx.clone(), rx] {
                cx.background_executor()
                    .spawn(async move {
                        while let Ok(read) = worker.recv().await {
                            read();
                        }
                    })
                    .detach();
            }
            tx
        });
        let (send, reply) = async_channel::bounded(1);
        self.pending = Some(reply.clone());
        let _ = jobs.force_send(Box::new(move || {
            if !send.is_closed() {
                let result = job(&send);
                let _ = send.try_send(result);
            }
        }));
        reply
    }
}

impl Workspace {
    /// Called by the existing checkpoint timer. A quiet workspace does no extra I/O.
    pub(super) fn refresh_history_list(
        &mut self,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_history.reads.received_generation != generation
            && self.file_history.reads.pending.is_none()
            && self
                .file_history
                .window
                .as_ref()
                .is_some_and(HistoryWindow::browsing_list)
        {
            self.execute_command(
                "history.update",
                json!({"generation":generation}),
                Call::background(["history.read"]),
                window,
                cx,
            );
        }
    }

    pub(super) fn update_history_list(
        &mut self,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reads = &self.file_history.reads;
        if reads.received_generation == generation || reads.pending.is_some() {
            return;
        }
        let Some(mut history) = self.file_history.window.take() else {
            return;
        };
        if history.browsing_list() {
            self.request_history_index(&mut history, Index::Update, window, cx);
        }
        self.file_history.window = Some(history);
    }

    pub(super) fn request_history_index(
        &mut self,
        history: &mut HistoryWindow,
        mode: Index,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.file_history.store.clone() else {
            return;
        };
        let project = history.project().to_owned();
        let file = match history.query() {
            Query::File(path) => Some(path.to_owned()),
            Query::Directory(directory) => {
                debug_assert_eq!(history.target(), directory);
                None
            }
            Query::Project => None,
        };
        let opening = matches!(mode, Index::Open);
        let document = &self.projects.active().editor.vim().doc;
        let saved = if opening
            && file
                .as_deref()
                .zip(document.path.as_deref())
                .is_some_and(|(a, b)| same_path(a, b))
            && document.modified()
        {
            Some(document.saved_version().file_bytes())
        } else {
            None
        };
        if !matches!(mode, Index::Update) {
            history.start_index(matches!(mode, Index::Explorer));
        }
        // A publication during the read must be picked up on the next tick.
        let generation = store.local_generation();
        let reply = self.file_history.reads.schedule(cx, move |send| {
            let focus = match mode {
                Index::Focus(entry) => Some(store.current_path(&entry)?),
                _ => None,
            };
            let entries = if let Some(path) = focus.as_ref().or(file.as_ref()) {
                let entries = store.list_file(&project, path)?;
                // Opening a browser is not an editing checkpoint. A first baseline still
                // permits a manually selected file outside the automatic watch filters.
                if opening && entries.is_empty() && !send.is_closed() {
                    let bytes = match saved {
                        Some(bytes) => Some(bytes),
                        None => disk_bytes(path)?,
                    };
                    if let Some(bytes) = bytes
                        && !send.is_closed()
                    {
                        store.capture(&project, path, &bytes, HistorySource::Baseline, None)?;
                    }
                    store.list_file(&project, path)?
                } else {
                    entries
                }
            } else {
                store.list_scope(&project, None)?
            };
            Ok(Loaded::Index { entries, focus })
        });
        self.file_history.reads.index_generation = Some(generation);
        self.watch_history(reply, window, cx);
    }

    pub(super) fn request_history_preview(
        &mut self,
        history: &mut HistoryWindow,
        entry: HistoryEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.file_history.store.clone() else {
            return;
        };
        history.start_preview(&entry);
        let read = history.snapshot_reader(&entry);
        let reply = self.file_history.reads.schedule(cx, move |send| {
            let snapshot = read(&store)?;
            anyhow::ensure!(!send.is_closed(), "cancelled");
            checked_text(&snapshot.bytes)?;
            if let Some(bytes) = &snapshot.before {
                checked_text(bytes)?;
            }
            let disk = Disk::read(&snapshot.path)?;
            Ok(Loaded::Detail(Box::new((entry, snapshot, disk))))
        });
        self.watch_history(reply, window, cx);
    }

    fn watch_history(&mut self, reply: Reply, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |view, cx| {
            let Ok(result) = reply.recv().await else {
                return;
            };
            let _ = cx.update(|window, cx| {
                view.update(cx, |ws, cx| ws.deliver_history(&reply, result, window, cx))
            });
        })
        .detach();
    }

    pub(super) fn deliver_history(
        &mut self,
        reply: &Reply,
        result: Result<Loaded>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A channel is unique per request, including close/reopen on the same row.
        if !self
            .file_history
            .reads
            .pending
            .as_ref()
            .is_some_and(|active| active.same_channel(reply))
        {
            return;
        }
        let index_generation = self.file_history.reads.index_generation;
        let completion = self.file_history.reads.completion.take();
        self.file_history.reads.cancel();
        let Some(mut history) = self.file_history.window.take() else {
            if let Some(reply) = completion {
                reply.finish(Err(Failure::cancelled()));
            }
            return;
        };
        if !self
            .projects
            .active_project()
            .is_some_and(|p| p.plugin_scope == history.owner())
        {
            self.file_history.close();
            if let Some(reply) = completion {
                reply.finish(Err(Failure::unavailable("inactive_target")));
            }
            return;
        }
        if let Some(generation) = index_generation {
            if !history.loading() && !history.browsing_list() {
                self.file_history.window = Some(history);
                if let Some(reply) = completion {
                    reply.finish(Err(Failure::cancelled()));
                }
                return;
            }
            self.file_history.reads.received_generation = generation;
        }
        history.finish_loading();
        if completion.as_ref().is_some_and(Completion::is_cancelled) {
            if let Some(reply) = completion {
                reply.finish(Err(Failure::cancelled()));
            }
            history.action_failed();
            self.file_history.window = Some(history);
            self.sync(window, cx);
            return;
        }
        let result = result.and_then(|loaded| self.publish_history(&mut history, loaded));
        if let Some(reply) = completion {
            reply.finish(
                result
                    .as_ref()
                    .map(|_| Value::Null)
                    .map_err(|_| Failure::failed("history_load_failed")),
            );
        }
        if result.is_err() {
            history.action_failed();
        }
        self.file_history.window = Some(history);
        // Consume the new frame's initial reveal now, so the first wheel event is not lost.
        self.advance_native_plugin(ScrollInput::Advance, ScrollInput::Advance, cx);
        self.follow_history_scroll(window, cx);
        self.sync_text_input(window, cx);
        self.refresh_footer(cx);
        self.update_cursor(window, cx);
        self.schedule_scroll(window, cx);
        if let Err(error) = result {
            self.warn_file_history(format!("{error:#}"), window, cx);
        }
        cx.notify();
    }

    fn publish_history(&mut self, history: &mut HistoryWindow, loaded: Loaded) -> Result<()> {
        match loaded {
            Loaded::Index { entries, focus } => {
                if let Some(path) = focus {
                    history.focus_file(path);
                    self.attach_history_explorer(history, false);
                }
                history.receive_entries(entries);
            }
            Loaded::Detail(detail) => {
                let (entry, snapshot, disk) = *detail;
                let (current, modified, buffer) =
                    self.history_current_with(history.owner(), &snapshot.path, None, || {
                        Ok(disk.bytes.clone().unwrap_or_default())
                    })?;
                let current_text = checked_text(&current)?;
                let mut comparison = Comparison::new(
                    entry,
                    snapshot.bytes,
                    current,
                    disk.bytes,
                    snapshot.path,
                    modified,
                    buffer,
                )
                .with_before(snapshot.before);
                comparison.disk_identity = disk.identity;
                comparison.document_version =
                    self.history_document_version(history.owner(), buffer);
                history.show_comparison(comparison);
                if let Some(store) = &self.file_history.store {
                    history.preload_versions(Arc::clone(store), current_text);
                }
            }
        }
        Ok(())
    }
}
