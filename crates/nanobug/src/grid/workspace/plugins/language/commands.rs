//! Candidate actions validate the live editor snapshot again at dispatch time.
use super::Workspace;
use crate::grid::workspace::command_bus::HostRegistry;
use crate::ui::components::grid_list::GridList;
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, History, NoArgs, Parameter, Repeat, Risk,
        TargetKind, Type,
    },
    shortcuts::bindings::{Binding, Layer, Variables},
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Pick {
    index: Option<usize>,
}

#[derive(Deserialize)]
struct Move {
    rows: isize,
}

pub(in crate::grid::workspace) fn default_bindings(keys: &mut Vec<Binding>) {
    for (key, id, when) in [
        ("Ctrl+n", "completion.next", "host.completion_active"),
        ("Ctrl+p", "completion.previous", "host.completion_active"),
        ("Ctrl+y", "completion.accept", "host.completion_active"),
        ("Down", "completion.next", "host.completion_visible"),
        ("Up", "completion.previous", "host.completion_visible"),
        ("Enter", "completion.accept", "host.completion_visible"),
        ("Tab", "completion.accept", "host.completion_visible"),
        ("Ctrl+e", "completion.cancel", "host.completion_pending"),
        ("Ctrl+z", "completion.cancel", "host.completion_pending"),
    ] {
        keys.push(
            Binding::new(Layer::Profile, key, id)
                .unwrap()
                .focus("editor")
                .when(when)
                .unwrap(),
        );
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn completion_variables(&self, vars: &mut Variables) {
        if !self.completion_pending() {
            return;
        }
        vars.set_host("completion_pending", true).unwrap();
        if let Some(popup) = &self.plugins.completion {
            let visible = self.completion_menu_in(self.layout.viewport_size).is_some();
            // Explicit native choices retain Ctrl+N/P/Y in a pane too small for the popup.
            if visible || (popup.prefix_start.is_some() && self.completion_items().is_some()) {
                vars.set_host("completion_active", true).unwrap();
            }
            if visible {
                vars.set_host("completion_visible", true).unwrap();
            }
        }
    }

    fn completion_pending(&self) -> bool {
        (self.plugins.completion.is_some() || self.plugins.completion_delay.is_some())
            && self.completion_target().is_some()
    }

    fn ready_candidates(&self) -> CommandResult<(usize, usize)> {
        self.completion_items()
            .map(|(items, selected)| (items.len(), selected))
            .ok_or_else(|| Failure::unavailable("no_current_candidates"))
    }
}

fn action(id: &str, label: &str) -> Definition {
    Definition::new(label, TargetKind::Focused)
        .permission(id)
        .risk(Risk::Low)
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    super::operations::register_commands(registry)?;
    for (id, name, delta) in [
        ("completion.next", "commands.completion_next", 1isize),
        ("completion.previous", "commands.completion_previous", -1),
    ] {
        registry.register_named::<NoArgs, ()>(
            id,
            action(id, name).repeat(Repeat::Allowed),
            |ws, r, _| {
                ws.language_editor(r)?;
                ws.ready_candidates().map(|_| ())
            },
            move |ws, ui, _, _| {
                let (count, selected) = ws.ready_candidates().unwrap();
                ws.plugins.completion.as_mut().unwrap().selection =
                    (selected as isize + delta).rem_euclid(count as isize) as usize;
                ui.cx.notify();
                Execution::success(())
            },
        )?;
    }
    registry.register_named::<Move, ()>(
        "completion.move",
        action("completion.move", "commands.completion_move")
            .parameter(Parameter::new("rows", Type::Integer))
            .repeat(Repeat::Allowed),
        |ws, r, _| {
            ws.language_editor(r)?;
            ws.ready_candidates().map(|_| ())
        },
        |ws, ui, _, args| {
            let (count, selected) = ws.ready_candidates().unwrap();
            ws.plugins.completion.as_mut().unwrap().selection =
                GridList::moved(selected, args.rows, count);
            ui.cx.notify();
            Execution::success(())
        },
    )?;
    registry.register_named::<NoArgs, ()>(
        "completion.cancel",
        action("completion.cancel", "commands.completion_cancel"),
        |ws, r, _| {
            ws.language_editor(r)?;
            if ws.completion_pending() {
                Ok(())
            } else {
                Err(Failure::unavailable("no_completion"))
            }
        },
        |ws, ui, _, _| {
            ws.dismiss_completion(ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<Pick, ()>(
        "completion.accept",
        action("edit.input", "commands.completion_accept")
            .parameter(Parameter::new("index", Type::Unsigned).optional())
            .history(History::Undoable("document".into())),
        |ws, r, args| {
            ws.language_editor(r)?;
            let (count, selected) = ws.ready_candidates()?;
            if args.index.unwrap_or(selected) < count {
                Ok(())
            } else {
                Err(Failure::unavailable("no_current_candidate"))
            }
        },
        |ws, ui, _, args| {
            let index = args
                .index
                .unwrap_or_else(|| ws.plugins.completion.as_ref().unwrap().selection);
            ws.accept_completion_at(index, ui.window, ui.cx);
            Execution::success(())
        },
    )
}
