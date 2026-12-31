//! Start Vim's literal argument without translating the user's binding back into keystrokes.
use super::{Workspace, command_bus::HostRegistry};
use nanobug::{
    commands::{
        Definition, Execution, Failure, FocusTarget, NoArgs, Risk, TargetKind, declare_commands,
    },
    shortcuts::{
        bindings::{Binding, Layer},
        vim::insert,
    },
    vim::Action,
};

pub(super) fn default_bindings(bindings: &mut Vec<Binding>) {
    for mode in ["insert", "replace"] {
        for key in [insert::LITERAL, insert::QUOTE] {
            bindings.push(
                Binding::new(Layer::Profile, key, LITERAL_INPUT.id)
                    .expect("literal input key")
                    .focus("editor")
                    .mode(mode)
                    .when("vim.enabled && !vim.pending")
                    .expect("literal input context"),
            );
        }
    }
}

declare_commands! {
    pub(super) fn register_commands(registry: &mut HostRegistry) {
        const LITERAL_INPUT: Command<NoArgs, ()> = "vim.literal_input" {
            definition: Definition::new("commands.literal_input", TargetKind::Focused)
                .permission("edit.input")
                .risk(Risk::Low),
            available: |ws: &Workspace, invocation, _| {
                if ws.keymap.vim_enabled
                    && invocation.target.focus == Some(FocusTarget::Editor)
                    && ws.projects.active().editor.vim().can_start_literal_input()
                    && !ws.has_active_composition()
                {
                    Ok(())
                } else {
                    Err(Failure::unavailable("literal_input_unavailable"))
                }
            },
            handler: |ws, ui, _, _| {
                ws.dismiss_completion(ui.cx);
                ws.run_vim(|vim, _| {
                    vim.start_literal_input();
                    Action::None
                }, ui.window, ui.cx);
                ws.sync(ui.window, ui.cx);
                Execution::success(())
            },
        }
    }
}
