//! A host action emitted by Vim is part of the command that ran its parser.
use super::Workspace;
use gpui::{Context, Window};
use nanobug::commands::{
    Call, Command, Execution, Failure, FocusTarget, Host, Invocation, Source, Status, TargetKind,
};

pub(in crate::grid::workspace) struct Dispatch {
    request: Invocation,
    result: Option<Execution<()>>,
}

impl Workspace {
    /// Preserve the syntax of one parser-issued call, even across confirmation.
    /// A host action cannot borrow this marker by copying the caller's identity.
    pub(in crate::grid::workspace) fn command_line_call(&self, id: &str) -> Call {
        let mut call = self.vim_call();
        if let Some(definition) = self.command_registry().definition(id) {
            call = call.sequence_step(definition.target);
            // Submitting Ex gives input back to terminal review. Retain the exact
            // document and pane, without claiming the closed prompt still owns focus.
            if definition.target != TargetKind::Focused
                && call.target().focus == Some(FocusTarget::Editor)
                && !call.has_explicit_target()
                && self.terminal_keys_active()
                && self.terminal_input_editor().is_none()
                && self.current_file(call.target())
            {
                let mut target = call.target().clone();
                target.focus = None;
                call = call.with_initial_target(target);
            }
        }
        call.with_command_line(id)
    }

    pub(in crate::grid::workspace) fn vim_destination(
        &mut self,
        id: &str,
        args: serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.execute_command(id, args, self.command_line_call(id), window, cx);
        self.follow_ex_command(result, window, cx);
    }

    pub(in crate::grid::workspace) fn invoke_vim_line<A: serde::Serialize + 'static, R: 'static>(
        &mut self,
        command: Command<A, R>,
        args: A,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let call = self.command_line_call(command.id);
        let result = self.invoke_command(command, args, call, window, cx);
        self.follow_ex_command(result, window, cx);
    }

    pub(in crate::grid::workspace) fn dispatch_vim(
        &mut self,
        request: &Invocation,
        run: impl FnOnce(&mut Self),
    ) -> Execution<()> {
        let parent = self.vim_dispatch.replace(Dispatch {
            request: request.clone(),
            result: None,
        });
        run(self);
        let current = std::mem::replace(&mut self.vim_dispatch, parent).expect("Vim dispatch");
        current.result.unwrap_or_else(|| Execution::success(()))
    }

    /// Native argument input (e.g. the character after a mark command) can
    /// enter Vim outside a bound command. A pending playback still owns it.
    pub(in crate::grid::workspace) fn vim_call(&self) -> Call {
        let call = self
            .vim_dispatch
            .as_ref()
            .map(|active| active.request.call.clone())
            .or_else(|| self.playback_call("vim.prompt.submit"))
            .unwrap_or_else(|| Call::user(Source::Vim));
        // Synchronous Ex statements may have edited the captured document.
        // Advance its snapshot here, never in a callback for a previous command.
        if self.ex_source_depth > 0 && self.current_file(call.target()) {
            if let Some(request) = self.vim_request() {
                request.record_document_write(self);
                let mut next = call.clone();
                if next.advance_document(self, None).is_ok() {
                    return next;
                }
            }
            if let Ok(target) = self.resolve(TargetKind::Focused, &Default::default()) {
                return call.with_initial_target(target);
            }
        }
        call
    }

    pub(in crate::grid::workspace) fn vim_request(&self) -> Option<&Invocation> {
        self.vim_dispatch.as_ref().map(|d| &d.request)
    }

    pub(in crate::grid::workspace) fn track_ex_document(&mut self) {
        if let Some(active) = &mut self.vim_dispatch {
            active.request.call.track_document_sequence();
        }
    }

    /// Vim statements can edit the current file directly. Only a successfully
    /// dispatched navigation can change which file receives the next statement.
    pub(in crate::grid::workspace) fn advance_ex_document(&mut self) -> bool {
        let Some(mut request) = self.vim_request().cloned() else {
            return true;
        };
        request.record_document_write(self);
        if request.call.advance_document(self, None).is_err()
            || !self.current_file(request.call.target())
        {
            self.set_vim_result(Execution::failure(Failure::unavailable("stale_target")));
            return false;
        }
        request.target = request.call.target().clone();
        self.vim_dispatch.as_mut().unwrap().request = request;
        true
    }

    pub(in crate::grid::workspace) fn set_vim_result(&mut self, result: Execution<()>) {
        if let Some(active) = &mut self.vim_dispatch {
            active.result = Some(result);
        }
    }

    /// Only ordinary execution failures can enter a Vim catch block. Neither
    /// an authority failure nor a cancelled operation can be ignored by a script.
    pub(in crate::grid::workspace) fn vim_stopped(&self) -> bool {
        self.vim_dispatch
            .as_ref()
            .and_then(|d| d.result.as_ref())
            .is_some_and(|result| {
                matches!(
                    result.status(),
                    Status::Denied | Status::Cancelled | Status::Unavailable
                )
            })
    }

    pub(in crate::grid::workspace) fn take_script_failure(&mut self) -> Option<Failure> {
        let active = self.vim_dispatch.as_mut()?;
        if active.result.as_ref()?.status() != Status::Failed {
            return None;
        }
        active.result.take()?.into_guarded()?.err()
    }
}
