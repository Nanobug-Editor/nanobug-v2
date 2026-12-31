//! The recent-entry prompt retains the exact history item and the initiating request.
use super::{RemoveProject, Workspace};
use crate::{
    grid::workspace::command_bus::HostRegistry, ui::components::grid_shortcut::GridShortcut,
};
use gpui::{Context, Task, Window};
use nanobug::{
    commands::{
        Call, CommandResult, Completion, Definition, Execution, Failure, History, Origin,
        OriginKind, Parameter, Risk, Source, TargetKind, Type,
    },
    i18n,
    shortcuts::bindings::{Binding, Layer},
};
use std::path::PathBuf;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: Option<PathBuf>,
}

pub(in crate::grid::workspace) struct Removal {
    done: Completion<()>,
    _cancel: Task<()>,
}

pub(super) fn register(registry: &mut HostRegistry) -> CommandResult<()> {
    registry.register_named::<Entry, ()>(
        "project.remove_recent",
        Definition::new("start.remove_project", TargetKind::Global)
            .permission("project.remove_recent")
            .risk(Risk::Medium)
            .history(History::Irreversible)
            .parameter(Parameter::new("path", Type::String).optional()),
        |ws, _, entry| {
            if ws.shortcut_context().modal != Some("recent") || ws.recent_removal.is_some() {
                return Err(Failure::unavailable("inactive_target"));
            }
            let current = ws
                .projects
                .start()
                .and_then(|p| p.picker.as_ref())
                .and_then(|p| p.selected_root());
            if current.is_none()
                || entry
                    .path
                    .as_deref()
                    .is_some_and(|path| Some(path) != current)
            {
                return Err(Failure::unavailable("no_selection"));
            }
            Ok(())
        },
        |ws, ui, req, _| {
            let root = ws
                .projects
                .start()
                .unwrap()
                .picker
                .as_ref()
                .unwrap()
                .selected_root()
                .unwrap()
                .to_owned();
            let (execution, done) = req.pending();
            let cancel = req.call.cancellation().clone();
            let watch = ui.cx.spawn_in(ui.window, async move |view, cx| {
                cancel.cancelled().await;
                let _ = cx.update(|window, cx| {
                    view.update(cx, |ws, cx| {
                        if ws.recent_removal.as_ref().is_some_and(|r| {
                            r.done
                                .invocation()
                                .call
                                .cancellation()
                                .same_request(&cancel)
                        }) {
                            ws.cancel_recent_removal();
                            ws.sync(window, cx);
                        }
                    })
                });
            });
            ws.cancel_pending_pane_input();
            ws.remove_recent_project = Some(RemoveProject { root });
            ws.recent_removal = Some(Removal {
                done,
                _cancel: watch,
            });
            ws.sync(ui.window, ui.cx);
            execution
        },
    )?;
    for (id, label) in [
        ("project.confirm_remove", "project_command.confirm"),
        ("project.cancel_remove", "project_command.cancel"),
    ] {
        registry.register_named::<Entry, ()>(
            id,
            Definition::new(label, TargetKind::Global)
                .permission(id)
                .sources([OriginKind::User])
                .risk(Risk::Low),
            |ws, req, _| {
                if req.call.chain().count() != 1
                    || !matches!(
                        req.call.origin(),
                        Origin::User(Source::Keyboard | Source::Pointer | Source::Menu)
                    )
                {
                    return Err(Failure::denied("close_confirmation_required"));
                }
                if ws.shortcut_context().modal != Some("remove_recent") {
                    return Err(Failure::unavailable("inactive_target"));
                }
                Ok(())
            },
            |ws, ui, req, _| {
                let confirmed = req.id == "project.confirm_remove";
                let result = ws.resolve_recent_removal(confirmed, ui.window, ui.cx);
                Execution::ready(result)
            },
        )?;
    }
    Ok(())
}

pub(super) fn bindings(items: &mut Vec<Binding>) {
    items.push(
        Binding::new(Layer::Profile, "d", "project.remove_recent")
            .unwrap()
            .modal("recent")
            .mode("browse"),
    );
    for (label, id) in [
        ("start.remove_yes", "project.confirm_remove"),
        ("start.remove_no", "project.cancel_remove"),
    ] {
        let key = GridShortcut::localized_button(i18n::text(label))
            .legend()
            .to_ascii_lowercase();
        for stroke in [&key, &key.to_ascii_uppercase()] {
            let mut binding = Binding::new(Layer::Profile, stroke, id)
                .unwrap()
                .modal("remove_recent");
            binding.primary = stroke == &key;
            items.push(binding);
        }
    }
    items.push(
        Binding::new(Layer::Profile, "Escape", "project.cancel_remove")
            .unwrap()
            .modal("remove_recent"),
    );
}

impl Workspace {
    pub(in crate::grid::workspace) fn cancel_recent_removal(&mut self) {
        self.remove_recent_project = None;
        if let Some(receipt) = self.recent_removal.take() {
            receipt.done.finish(Err(Failure::cancelled()));
        }
    }
    pub(super) fn removal_keys(&self) -> [Option<String>; 2] {
        let hints = self.command_hints();
        [
            hints.primary("project.confirm_remove"),
            hints.primary("project.cancel_remove"),
        ]
    }
    pub(in crate::grid::workspace) fn finish_remove_recent_project(
        &mut self,
        confirm: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = if confirm {
            "project.confirm_remove"
        } else {
            "project.cancel_remove"
        };
        self.run_user_command(
            id,
            serde_json::json!({}),
            Call::user(Source::Pointer),
            window,
            cx,
        );
    }
    fn resolve_recent_removal(
        &mut self,
        confirm: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let prompt = self
            .remove_recent_project
            .take()
            .ok_or_else(|| Failure::unavailable("inactive_target"))?;
        let receipt = self.recent_removal.take();
        let current = self
            .projects
            .start()
            .and_then(|p| p.picker.as_ref())
            .and_then(|p| p.selected_root());
        let outcome = if !confirm || receipt.as_ref().is_some_and(|r| r.done.is_cancelled()) {
            Err(Failure::cancelled())
        } else if current != Some(prompt.root.as_path()) {
            Err(Failure::unavailable("stale_target"))
        } else {
            self.recent_projects
                .remove(&prompt.root)
                .map(|()| {
                    self.projects
                        .refresh_project_pickers(&self.recent_projects.roots)
                })
                .map_err(|_| Failure::failed("recent_write_failed"))
        };
        if let Some(receipt) = receipt {
            receipt.done.finish(outcome.clone());
        }
        self.sync(window, cx);
        if confirm { outcome } else { Ok(()) }
    }
}
