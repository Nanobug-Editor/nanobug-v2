//! Check named Session buffers against disk and confirm a conflicting reload.

use super::{Context, Window, Workspace, i18n, resolve_buffer};
use nanobug::commands::{Execution, Failure, Invocation};

impl Workspace {
    /// Compare the disk version of all named buffers or the selected buffer in this Session.
    pub(in crate::grid::workspace) fn ex_checktime(
        &mut self,
        invocation: &Invocation,
        selector: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        self.finish_editor_input(window, cx);
        let number = if !selector.is_empty() {
            let Some(number) = resolve_buffer(self.projects.active(), selector) else {
                self.set_status(i18n::text("vim_bracket.no_buffer").into());
                return Execution::failure(Failure::unavailable("document_unavailable"));
            };
            Some(number)
        } else {
            None
        };
        self.check_loaded_files(&invocation.call, number, Some(invocation), window, cx)
    }
}
