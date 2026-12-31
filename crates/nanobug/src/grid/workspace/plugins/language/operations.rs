//! Resolve requests from Vim and Ex without replacing the caller's permissions or target.
use super::{LanguageDisplay, Workspace};
use crate::grid::workspace::command_bus::HostRegistry;
use nanobug::commands::{
    CommandResult, Completion, Definition, Execution, Failure, FocusTarget, Invocation, NoArgs,
    OriginKind, Risk, TargetKind, Visibility,
};
use nanobug::plugins::package::Provider;

/// An editor request can disappear before a provider replies, for example when
/// the user dismisses the popup or types the next character.
#[derive(Default)]
pub(in crate::grid::workspace::plugins) struct Response(Option<Completion<()>>);

impl Response {
    pub(in crate::grid::workspace::plugins) fn begin(
        request: &Invocation,
    ) -> (Execution<()>, Self) {
        let (execution, done) = request.pending();
        (execution, Self(Some(done)))
    }

    pub(in crate::grid::workspace::plugins) fn invocation(&self) -> CommandResult<&Invocation> {
        self.0
            .as_ref()
            .map(Completion::invocation)
            .ok_or_else(Failure::cancelled)
    }

    pub(in crate::grid::workspace::plugins) fn check(&self, ws: &Workspace) -> CommandResult<()> {
        self.invocation()?.revalidate(ws)
    }

    pub(in crate::grid::workspace::plugins) fn record_edit(&self, ws: &Workspace) {
        if let Some(done) = &self.0 {
            done.invocation().record_document_write(ws);
        }
    }

    // Opening a results list intentionally transfers focus to the manager.
    // The source editor and its version must still be the same.
    pub(super) fn owns_list(&self, ws: &Workspace) -> bool {
        self.0
            .as_ref()
            .is_some_and(|done| !done.is_cancelled() && ws.current_file(&done.invocation().target))
    }

    pub(in crate::grid::workspace::plugins) fn finish(&mut self, result: CommandResult<()>) {
        if let Some(done) = self.0.take() {
            done.finish(result);
        }
    }
}

impl Drop for Response {
    fn drop(&mut self) {
        self.finish(Err(Failure::cancelled()));
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn language_editor(
        &self,
        request: &Invocation,
    ) -> CommandResult<()> {
        if request.target.focus == Some(FocusTarget::Editor)
            && self.current_file(&request.target)
            && !self.plugins.owns_input()
            && !self.modal_open()
            && self.hover_navigation().is_none()
            && !self.terminal_keys_active()
            && !self.has_active_composition()
            && !self.projects.active().editor.is_file_surface()
        {
            Ok(())
        } else {
            Err(Failure::unavailable("inactive_language_editor"))
        }
    }
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    super::super::ex_languages::register_commands(registry)?;
    super::super::formatting::register_commands(registry)?;
    super::super::profiles::register_commands(registry)?;
    registry.register_named::<NoArgs, ()>(
        "completion.automatic",
        Definition::new("commands.completion_automatic", TargetKind::Focused)
            .visibility(Visibility::Internal)
            .sources([OriginKind::Background])
            .permission("completion.automatic")
            .risk(Risk::Low),
        |ws, r, _| {
            ws.language_editor(r)?;
            ws.completion_target()
                .map(|_| ())
                .ok_or_else(|| Failure::unavailable("no_completion"))
        },
        |ws, ui, r, _| {
            ws.request_language(
                r,
                Provider::Complete,
                LanguageDisplay::Completion { automatic: true },
                ui.window,
                ui.cx,
            )
        },
    )?;
    for (id, label, kind) in [
        (
            "completion.request",
            "commands.completion_request",
            Provider::Complete,
        ),
        (
            "diagnostics.request",
            "commands.diagnostic_request",
            Provider::Diagnose,
        ),
        (
            "language.definition",
            "commands.language_definition",
            Provider::Definition,
        ),
    ] {
        let mut definition = Definition::new(label, TargetKind::Focused)
            .permission(id)
            .risk(Risk::Low);
        if kind == Provider::Definition {
            definition = definition.navigates();
        }
        registry.register_named::<NoArgs, ()>(
            id,
            definition,
            |ws, r, _| ws.language_editor(r),
            move |ws, ui, r, _| {
                ws.dismiss_completion(ui.cx);
                let display = if kind == Provider::Complete && ws.completion_target().is_some() {
                    LanguageDisplay::Completion { automatic: false }
                } else {
                    LanguageDisplay::List
                };
                ws.request_language(r, kind, display, ui.window, ui.cx)
            },
        )?;
    }
    for (id, label) in [
        ("language.outline", "commands.language_outline"),
        ("language.fold", "commands.language_fold"),
    ] {
        registry.register_named::<NoArgs, ()>(
            id,
            Definition::new(label, TargetKind::Focused)
                .permission(id)
                .risk(Risk::Low),
            |ws, request, _| ws.language_editor(request),
            move |ws, ui, _, _| {
                Execution::ready(if id == "language.outline" {
                    ws.plugin_outline(ui.window, ui.cx)
                } else {
                    ws.plugin_fold(ui.window, ui.cx)
                })
            },
        )?;
    }
    Ok(())
}
