//! Input in the loaded-path filter stays separate from filesystem mutation prompts.
use super::super::{Workspace, command_bus::HostRegistry, input_fields, layout::Focus};
use crate::{
    grid::{render::MessageLevel, windows::manager::TreeFilter},
    ui::components::{grid_confirm::GridConfirm, grid_shortcut::GridShortcut},
};
use gpui::{Context, MouseButton, MouseDownEvent, Window};
use nanobug::{
    animation::scroll::ScrollInput,
    commands::{
        Call, CommandResult, Definition, Execution, Failure, Invocation, NoArgs, OriginKind,
        Parameter, Repeat, Risk, Source, TargetKind, Type,
    },
    i18n,
    shortcuts::bindings::{Binding, Layer},
};

#[derive(serde::Deserialize)]
struct Selection {
    row: usize,
}

#[derive(serde::Deserialize)]
struct Scroll {
    rows: isize,
}

fn permit(ws: &Workspace, inv: &Invocation) -> CommandResult<()> {
    input_fields::permit(ws, inv, ws.tree_filter_active())
}

fn definition(id: &str, title: &str) -> Definition {
    Definition::new(title, TargetKind::Global)
        .sources([OriginKind::User])
        .permission(id)
        .risk(Risk::Low)
}

impl Workspace {
    pub(in crate::grid::workspace) fn tree_filter_active(&self) -> bool {
        self.tree_filter().is_some()
            && self.shortcut_modal() == Some("explorer_filter")
            && self.tree_filter_owner_active()
    }

    fn tree_filter_owner_active(&self) -> bool {
        self.manager_dialog
            .as_ref()
            .zip(self.projects.active_project())
            .is_some_and(|(dialog, project)| {
                project.plugin_scope == dialog.scope
                    && project.focus == Focus::Manager
                    && project
                        .manager
                        .as_ref()
                        .is_some_and(|manager| manager.tree().root == dialog.directory)
            })
    }

    pub(in crate::grid::workspace) fn retire_inactive_tree_filter(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tree_filter().is_some() && !self.tree_filter_owner_active() {
            self.finish_text_input(window, cx);
            self.notifications.clear_tree_filter_notices();
            self.manager_dialog = None;
        }
    }

    pub(in crate::grid::workspace) fn tree_filter(&self) -> Option<&TreeFilter> {
        self.manager_dialog.as_ref()?.filter()
    }

    fn tree_filter_mut(&mut self) -> Option<&mut TreeFilter> {
        self.manager_dialog.as_mut()?.filter_mut()
    }

    /// A committed query can replace the file under the first press of a double click.
    pub(in crate::grid::workspace) fn flush_tree_filter_hit(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.button != MouseButton::Left
            || self.pending_text_opening().is_none()
            || self.shortcut_modal() != Some("explorer_filter")
        {
            return false;
        }
        let hit = |ws: &Self| {
            let filter = ws.tree_filter()?;
            let row = filter.hit(event, ws.manager_dialog_area()?, ws.metrics)?;
            filter.entry_index(row)
        };
        let before = hit(self);
        self.flush_pending_text(window, cx);
        before != hit(self)
    }

    fn change_filter_selection<R>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut TreeFilter) -> R,
    ) -> R {
        let filter = self.tree_filter_mut().expect("active tree filter");
        let before = filter.selected_index();
        let result = change(filter);
        if before != filter.selected_index()
            && self.keymap.resolver.prefix().is_some()
            && self.shortcut_modal() == Some("explorer_filter")
        {
            // A printable prefix can arrive between the wheel event and this frame.
            self.flush_pending_text(window, cx);
            if self.keymap.resolver.prefix().is_some() {
                self.cancel_registered_prefix(cx);
            }
        }
        result
    }

    pub(in crate::grid::workspace) fn advance_tree_filter(
        &mut self,
        input: ScrollInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(area) = self.manager_dialog_area() else {
            return false;
        };
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        self.change_filter_selection(window, cx, |filter| filter.track(area, input, now))
    }

    pub(super) fn filter_click(
        &mut self,
        id: &str,
        args: serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_user_command(id, args, Call::user(Source::Pointer), window, cx);
    }

    pub(in crate::grid::workspace) fn filter_controls(&self) -> (GridConfirm<bool>, String) {
        let hints = self.command_hints();
        let action = |id| hints.primary(id);
        let buttons = GridConfirm::new([
            (
                true,
                GridShortcut::assigned_label(
                    i18n::text("manager.locate"),
                    action("explorer.filter_accept").as_deref(),
                ),
            ),
            (
                false,
                GridShortcut::assigned_label(
                    i18n::text("palette.cancel"),
                    action("explorer.filter_cancel").as_deref(),
                ),
            ),
        ]);
        let key = |id| action(id).unwrap_or_else(|| i18n::text("palette.unbound").to_string());
        let hint = format!(
            "{}: {}/{}",
            i18n::text("palette.navigate"),
            key("explorer.filter_up"),
            key("explorer.filter_down")
        );
        (buttons, hint)
    }

    pub(in crate::grid::workspace) fn explorer_filter_key(&self) -> Option<String> {
        if self.projects.active_project()?.focus != Focus::Manager || self.modal_open() {
            return None;
        }
        self.command_hints().primary("explorer.filter")
    }
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    registry.register_named::<Scroll, ()>(
        "explorer.filter_scroll",
        definition("explorer.filter_scroll", "file_tree.filter_scroll")
            .repeat(Repeat::Allowed)
            .parameter(Parameter::new("rows", Type::Integer).default_value(1)),
        |ws, inv, args| {
            permit(ws, inv)?;
            if args.rows.unsigned_abs() > 100_000 {
                return Err(Failure::failed("invalid_parameter"));
            }
            Ok(())
        },
        |ws, ui, _, args| {
            ws.repaint_tree_filter(ScrollInput::Wheel(args.rows), ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<Selection, ()>(
        "explorer.filter_select",
        definition("explorer.filter_select", "file_tree.filter_select")
            .parameter(Parameter::new("row", Type::Unsigned)),
        |ws, inv, args| {
            permit(ws, inv)?;
            if ws
                .tree_filter()
                .is_none_or(|filter| args.row >= filter.len())
            {
                return Err(Failure::unavailable("inactive_target"));
            }
            Ok(())
        },
        |ws, ui, _, args| {
            ws.change_filter_selection(ui.window, ui.cx, |filter| filter.select(args.row));
            ws.repaint_tree_filter(ScrollInput::Advance, ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<input_fields::FieldArgs, ()>(
        "explorer.filter_text",
        input_fields::definition(
            "explorer.filter_text",
            "file_tree.filter_text",
            TargetKind::Global,
        ),
        |ws, inv, _| permit(ws, inv),
        |ws, ui, _, args| {
            ws.manager_dialog
                .as_mut()
                .unwrap()
                .edit(args.action, args.extend);
            ws.repaint_tree_filter(ScrollInput::Advance, ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<NoArgs, ()>(
        "explorer.filter_paste",
        input_fields::paste_definition(
            "explorer.filter_paste",
            "file_tree.filter_paste",
            TargetKind::Global,
        ),
        |ws, inv, _| permit(ws, inv),
        |ws, ui, _, _| {
            let Some(text) = ui.cx.read_from_clipboard().and_then(|item| item.text()) else {
                return Execution::failure(Failure::unavailable("empty_clipboard"));
            };
            ws.manager_dialog.as_mut().unwrap().insert(&text);
            ws.repaint_tree_filter(ScrollInput::Advance, ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    for (id, title, delta) in [
        ("explorer.filter_up", "file_tree.filter_up", -1),
        ("explorer.filter_down", "file_tree.filter_down", 1),
    ] {
        registry.register_named::<NoArgs, ()>(
            id,
            definition(id, title).repeat(Repeat::Allowed),
            |ws, inv, _| permit(ws, inv),
            move |ws, ui, _, _| {
                ws.tree_filter_mut().unwrap().move_by(delta);
                ws.repaint_tree_filter(ScrollInput::Reveal, ui.window, ui.cx);
                Execution::success(())
            },
        )?;
    }
    for (id, title) in [
        ("explorer.filter_accept", "file_tree.filter_accept"),
        ("explorer.filter_cancel", "file_tree.filter_cancel"),
    ] {
        registry.register_named::<NoArgs, ()>(
            id,
            definition(id, title),
            |ws, inv, _| {
                permit(ws, inv)?;
                if inv.id == "explorer.filter_accept"
                    && ws.tree_filter().and_then(TreeFilter::selected).is_none()
                {
                    return Err(Failure::unavailable("no_selection"));
                }
                Ok(())
            },
            |ws, ui, inv, _| {
                let dialog = ws.manager_dialog.take().unwrap();
                ws.notifications.clear_tree_filter_notices();
                let accept = inv.id == "explorer.filter_accept";
                let selected = dialog.filter().and_then(|filter| filter.selected());
                let located = accept
                    && selected.is_some_and(|entry| {
                        ws.projects
                            .active_mut()
                            .manager
                            .as_mut()
                            .is_some_and(|manager| manager.locate_filtered(entry))
                    });
                let scroll = if located {
                    ScrollInput::Reveal
                } else {
                    ScrollInput::Advance
                };
                ws.repaint(
                    [scroll, ScrollInput::Advance, ScrollInput::Advance],
                    ui.window,
                    ui.cx,
                );
                if accept && !located {
                    let failure = Failure::unavailable("stale_path");
                    ws.notifications.mark_reported(inv, &failure);
                    ws.manager_notice(
                        dialog.scope,
                        MessageLevel::Warning,
                        i18n::text("manager.filter_changed").into(),
                        ui.window,
                        ui.cx,
                    );
                    return Execution::failure(failure);
                }
                Execution::success(())
            },
        )?;
    }
    Ok(())
}

pub(super) fn default_bindings(bindings: &mut Vec<Binding>) {
    bindings.extend(input_fields::bindings(
        "explorer_filter",
        "explorer.filter_text",
    ));
    bindings.extend(
        input_fields::paste_bindings("explorer.filter_paste").map(|b| b.modal("explorer_filter")),
    );
    for (key, id) in [
        ("Enter", "explorer.filter_accept"),
        ("Escape", "explorer.filter_cancel"),
        ("Up", "explorer.filter_up"),
        ("Down", "explorer.filter_down"),
    ] {
        bindings.push(
            Binding::new(Layer::Profile, key, id)
                .unwrap()
                .modal("explorer_filter"),
        );
    }
}
