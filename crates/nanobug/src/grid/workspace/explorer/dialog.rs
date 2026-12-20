//! Route the manager's filename and recycle dialogs through the workspace input and file workers.

use super::Workspace;
use crate::{
    grid::{
        render::{MessageLevel, Rect},
        windows::{file_picker::Delete, manager::FileRequest},
        workspace::file_operations::Operation,
    },
    ui::components::grid_dialog::GridDialog,
};
use gpui::{Context, KeyDownEvent, MouseDownEvent, Window};
use nanobug::{
    filesystem::{FileTransfers, OperationHistory},
    i18n,
};

impl Workspace {
    pub(in crate::grid::workspace) fn manager_dialog_area(&self) -> Option<Rect> {
        self.manager_dialog.as_ref()?;
        let area = self.layout.visible_region(self.layout.pane_area());
        Some(GridDialog::new(area).centered(60, 5))
    }

    pub(in crate::grid::workspace) fn manager_dialog_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let dialog = self.manager_dialog.as_mut().expect("visible file action");
        if dialog.busy {
            return true;
        }
        if !dialog.composition.is_empty() {
            return false;
        }
        let key = &event.keystroke;
        let mods = key.modifiers;
        let raw = key.key.as_str();
        if !mods.modified() {
            let choice = match raw {
                "escape" => Some(false),
                "enter" => Some(true),
                _ => dialog.buttons().key(raw),
            };
            if let Some(confirm) = choice {
                if !event.is_held {
                    self.held_close_key = Some(raw.into());
                    self.finish_manager_dialog(confirm, window, cx);
                }
                return true;
            }
        }
        if !dialog.accepts_text() {
            return true;
        }
        if (mods.control || mods.platform) && !mods.alt && raw == "v" {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                dialog.insert(&text);
            }
        } else if !dialog.edit(key) {
            return false;
        }
        self.sync(window, cx);
        true
    }

    pub(in crate::grid::workspace) fn press_manager_dialog(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(area) = self.manager_dialog_area() else {
            return;
        };
        let dialog = self.manager_dialog.as_mut().unwrap();
        if let Some(confirm) = dialog.press(event, area, self.metrics, &self.spacing) {
            self.finish_manager_dialog(confirm, window, cx);
        } else {
            self.sync(window, cx);
        }
    }

    fn finish_manager_dialog(
        &mut self,
        confirm: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.manager_dialog.as_mut() else {
            return;
        };
        if dialog.busy {
            return;
        }
        let scope = dialog.scope;
        if !confirm
            || !self
                .projects
                .active_project()
                .is_some_and(|p| p.plugin_scope == scope)
        {
            self.manager_dialog = None;
            self.sync(window, cx);
            return;
        }
        let directory = dialog.directory.clone();
        let operation = match &dialog.request {
            FileRequest::NewFile if dialog.value.ends_with(['/', '\\']) => {
                self.manager_notice(
                    scope,
                    MessageLevel::Warning,
                    i18n::text("picker.invalid_name").into(),
                    window,
                    cx,
                );
                return;
            }
            FileRequest::NewFile => Operation::Create(dialog.value.clone()),
            FileRequest::NewFolder => Operation::Create(format!("{}/", dialog.value)),
            FileRequest::Rename(path, _) => Operation::Rename(path.clone(), dialog.value.clone()),
            FileRequest::Trash(paths) => Operation::Delete(Delete {
                paths: paths.clone(),
                permanent: false,
            }),
        };
        dialog.composition.clear();
        dialog.busy = true;
        let dirty = self.projects.dirty_paths().collect::<Vec<_>>();
        let roots = self.file_operation_roots();
        let mut transfers = FileTransfers::default();
        transfers.set_history(self.file_history.store.as_ref().map(|store| {
            OperationHistory::new(store.clone(), self.projects.active().root.clone())
                .with_roots(roots.clone())
        }));
        let worker = cx
            .background_executor()
            .spawn(async move { operation.run(Some(&directory), &mut transfers, &dirty, &roots) });
        cx.spawn_in(window, async move |workspace, cx| {
            let outcome = worker.await;
            let _ = cx.update(|window, cx| {
                let _ = workspace.update(cx, |ws, cx| {
                    ws.reconcile_file_operations(&outcome.changes);
                    let mut level = outcome.level;
                    let mut message = outcome.status;
                    // Keep an invalid name editable. Never offer a partially completed batch again.
                    if outcome.level == MessageLevel::Error
                        && outcome.changes.is_empty()
                        && let Some(dialog) = &mut ws.manager_dialog
                        && !matches!(dialog.request, FileRequest::Trash(_))
                    {
                        dialog.busy = false;
                    } else {
                        ws.manager_dialog = None;
                    }
                    if let Some(path) = outcome.select
                        && let Some(project) = ws
                            .projects
                            .active_project_mut()
                            .filter(|p| p.plugin_scope == scope)
                        && let Some(manager) = &mut project.manager
                        && let Err(error) = manager.reveal_path(&path)
                    {
                        level = MessageLevel::Warning;
                        message = format!("{message} · {error:#}");
                    }
                    if !message.is_empty() {
                        ws.manager_notice(scope, level, message, window, cx);
                    }
                    ws.sync(window, cx);
                });
            });
        })
        .detach();
        self.sync(window, cx);
    }
}
