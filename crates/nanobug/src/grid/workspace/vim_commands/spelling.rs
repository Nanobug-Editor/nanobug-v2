//! Choose an indexed suggestion without replaying the default physical key.
use super::{HostRegistry, active_document};
use nanobug::commands::{
    Definition, Failure, FocusTarget, History, Parameter, Risk, TargetKind, Type, declare_commands,
};
use serde::Deserialize;

#[derive(Deserialize)]
pub(in crate::grid::workspace) struct Suggestion {
    pub(in crate::grid::workspace) index: usize,
}

declare_commands! {
    pub(super) fn register_commands(registry: &mut HostRegistry) {
        const CHOOSE: Command<Suggestion, ()> = "vim.spell.choose" {
            definition: Definition::new("commands.vim_spell_choose", TargetKind::Focused)
                .permission("edit.vim")
                .risk(Risk::Medium)
                .history(History::Undoable("document".into()))
                .parameter(Parameter::new("index", Type::Unsigned)),
            available: |ws, request, args| {
                active_document(ws, request)?;
                if request.target.focus == Some(FocusTarget::Editor)
                    && ws.projects.active().editor.vim().can_choose_spelling(args.index)
                {
                    Ok(())
                } else {
                    Err(Failure::unavailable("vim_unavailable"))
                }
            },
            handler: |ws, ui, request, args| ws.dispatch_vim(request, |ws| {
                ws.run_vim(|vim, _| {
                    vim.choose_spelling(args.index);
                    nanobug::vim::Action::None
                }, ui.window, ui.cx);
            }),
        }
    }
}
