//! Route Explorer dialogs to local navigation or the separate file mutation worker.

use super::Workspace;
use crate::{
    grid::{
        render::{MessageLevel, Rect},
        windows::{file_picker::Delete, manager::FileRequest},
        workspace::file_operations::Operation,
    },
    ui::components::grid_dialog::GridDialog,
};
use gpui::{Context, MouseDownEvent, Window};
use nanobug::{
    filesystem::{FileTransfers, OperationHistory},
    i18n,
};

impl Workspace {
    pub(in crate::grid::workspace) fn manager_dialog_area(&self) -> Option<Rect> {
        self.manager_dialog.as_ref()?;
        let area = self.layout.visible_region(self.layout.pane_area());
        let dialog = GridDialog::new(area);
        Some(if let Some(filter) = self.tree_filter() {
            dialog.centered(68, filter.height())
        } else {
            dialog.centered(60, 5)
        })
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
        if let Some(filter) = self.tree_filter() {
            use serde_json::json;
            if let Some(row) = filter.hit(event, area, self.metrics) {
                if event.click_count == 2 {
                    self.filter_click("explorer.filter_accept", json!({}), window, cx);
                } else {
                    self.filter_click("explorer.filter_select", json!({"row":row}), window, cx);
                }
                return;
            }
            let (buttons, _) = self.filter_controls();
            let dialog = self.manager_dialog.as_mut().unwrap();
            if let Some(confirm) = dialog.press(event, area, self.metrics, &self.spacing, &buttons)
            {
                self.filter_click(
                    if confirm {
                        "explorer.filter_accept"
                    } else {
                        "explorer.filter_cancel"
                    },
                    json!({}),
                    window,
                    cx,
                );
            } else {
                self.repaint_tree_filter(
                    nanobug::animation::scroll::ScrollInput::Advance,
                    window,
                    cx,
                );
            }
            return;
        }
        let buttons = self
            .command_hints()
            .file_responses(!self.manager_dialog.as_ref().unwrap().accepts_text());
        let dialog = self.manager_dialog.as_mut().unwrap();
        if let Some(confirm) = dialog.press(event, area, self.metrics, &self.spacing, &buttons) {
            self.press_file_response(confirm, window, cx);
        } else {
            self.sync(window, cx);
        }
    }

    pub(in crate::grid::workspace) fn run_manager_mutation(
        &mut self,
        mut dialog: crate::grid::windows::manager::ManagerDialog,
        completion: nanobug::commands::Completion<serde_json::Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use nanobug::commands::Failure;
        let scope = dialog.scope;
        let directory = dialog.directory.clone();
        let operation = match &dialog.request {
            FileRequest::Filter(_) => {
                completion.finish(Err(Failure::unavailable("inactive_focus")));
                return;
            }
            FileRequest::NewFile if dialog.value.ends_with(['/', '\\']) => {
                self.manager_notice(
                    scope,
                    MessageLevel::Warning,
                    i18n::text("picker.invalid_name").into(),
                    window,
                    cx,
                );
                completion.finish(Err(Failure::failed("invalid_name")));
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
        self.manager_dialog = Some(dialog);
        let dirty = self.projects.dirty_paths().collect::<Vec<_>>();
        let roots = self.file_operation_roots();
        let mut transfers = FileTransfers::default();
        transfers.set_history(self.file_history.store.as_ref().map(|store| {
            OperationHistory::new(store.clone(), self.projects.active().root.clone())
                .with_roots(roots.clone())
        }));
        let cancellation = completion.invocation().call.cancellation().clone();
        let worker = cx.background_executor().spawn(async move {
            (!cancellation.is_cancelled()).then(|| {
                operation.run(
                    Some(&directory),
                    &mut transfers,
                    &dirty,
                    &roots,
                    &cancellation,
                )
            })
        });
        cx.spawn_in(window, async move |workspace, cx| {
            let outcome = worker.await;
            let _ = cx.update(|window, cx| {
                let _ = workspace.update(cx, |ws, cx| {
                    let owned = ws
                        .manager_dialog
                        .as_ref()
                        .is_some_and(|dialog| dialog.scope == scope && dialog.busy);
                    if owned {
                        ws.manager_dialog = None;
                    }
                    let Some(outcome) = outcome else {
                        completion.finish(Err(Failure::cancelled()));
                        ws.sync(window, cx);
                        return;
                    };
                    ws.reconcile_file_operations(&outcome.changes);
                    if !owned
                        || !ws
                            .projects
                            .active_project()
                            .is_some_and(|p| p.plugin_scope == scope)
                    {
                        completion.finish(Err(Failure::unavailable("inactive_target")));
                        ws.sync(window, cx);
                        return;
                    }
                    completion.finish(if outcome.level == MessageLevel::Error {
                        Err(Failure::failed("file_mutation_failed"))
                    } else {
                        Ok(serde_json::Value::Null)
                    });
                    let mut level = outcome.level;
                    let mut message = outcome.status;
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
