//! Publication adapters coordinate retained views and immediate local input in one event turn.

use super::Workspace;
use gpui::{Context, Window};

mod shell;
pub(super) use shell::{ShellPublication, ShellStamp};
#[cfg(all(test, windows))]
mod editor_tests;
#[cfg(all(test, windows))]
mod markdown_tests;

impl Workspace {
    /// Accept the current Session view and invalidate every dependent native layer together.
    /// IME and focus synchronize now; pixels are produced by the existing GPUI frame loop.
    pub(in crate::grid::workspace) fn publish_plugin_ui(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.flush_plugin_open_files(window, cx);
        self.prepare_market_preview(window, cx);
        self.sync_readme_syntax(window, cx);
        self.flush_file_history_actions(window, cx);
        self.flush_file_conflict_actions(window, cx);
        self.sync_native_plugin_panel();
        self.prepare_native_view(cx);
        self.plugins.surface.invalidate_native();
        self.refresh_footer(cx);
        self.sync_text_input(window, cx);
        self.update_cursor(window, cx);
        self.schedule_scroll(window, cx);
        cx.notify();
    }
}
