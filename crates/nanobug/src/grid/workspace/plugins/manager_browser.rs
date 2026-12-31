//! Dispatch mouse and keyboard through the same plugin browser commands.
use super::*;
use crate::grid::windows::plugin_manager::BrowserHit;
use nanobug::plugins::package::Readmes;
use serde_json::json;

impl Workspace {
    pub(in crate::grid::workspace) fn prepare_market_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.plugins.open {
            return;
        }
        let view = self.plugin_manager_view();
        if !view.uses_plugin_list_layout() {
            return;
        }
        let Some(index) = view.market_index() else {
            return;
        };
        let catalog = self.plugins.view.catalog.clone();
        if self
            .plugins
            .manager
            .inspector
            .preview
            .as_ref()
            .is_some_and(|(entries, i, _)| Arc::ptr_eq(entries, &catalog) && index == *i)
        {
            return;
        }
        self.plugins.manager.inspector.preview = Some((catalog.clone(), index, Readmes::default()));
        let entry = catalog[index].clone();
        let job = cx.background_executor().spawn(async move {
            Readmes::preview(&entry.zip, &entry.identity, &entry.version).unwrap_or_default()
        });
        cx.spawn_in(window, async move |workspace, cx| {
            let docs = job.await;
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |workspace, cx| {
                    let Some((entries, i, preview)) =
                        &mut workspace.plugins.manager.inspector.preview
                    else {
                        return;
                    };
                    if Arc::ptr_eq(entries, &catalog) && *i == index {
                        *preview = docs;
                        workspace.plugin_refresh(window, cx);
                    }
                })
            });
        })
        .detach();
    }

    pub(super) fn focus_inspector(&mut self, page: Detail) -> bool {
        let view = self.plugin_manager_view();
        if view.reading_review() {
            return true;
        }
        let Some(namespace) = view.browser_namespace() else {
            return false;
        };
        self.plugins.manager.focus_detail(namespace, page);
        true
    }

    pub(super) fn move_inspector(&mut self, delta: isize) {
        if !self.focus_inspector(self.plugins.manager.detail_page) {
            return;
        }
        let state = self
            .plugin_manager_view()
            .browser_state(self.plugin_manager_area());
        state.move_by(
            &mut self.plugins.manager,
            delta,
            self.scroll_epoch.elapsed().as_secs_f64(),
        );
    }

    /// Decode the measured hit once. Selection must succeed before a double click can activate it.
    pub(super) fn click_browser(
        &mut self,
        hit: BrowserHit,
        double: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match hit {
            BrowserHit::Blocked => {}
            BrowserHit::Filter => self.manager_command("plugins.filter", json!({}), window, cx),
            BrowserHit::Source(index) => {
                self.manager_command("plugins.source", json!({"index":index}), window, cx)
            }
            BrowserHit::Row(index) => self.click_manager_row("source", index, double, window, cx),
            BrowserHit::DetailRow(index) => {
                self.click_manager_row("detail", index, double, window, cx)
            }
            BrowserHit::Detail(page) => {
                if let Some(index) = page.browser_tab() {
                    self.manager_command("plugins.detail", json!({"index":index}), window, cx);
                }
            }
            BrowserHit::Focus => {
                if self.plugins.manager.detail.is_none() {
                    self.manager_command("plugins.toggle_pane", json!({}), window, cx);
                }
            }
            BrowserHit::Action(action) => self.manager_command(action.id(), json!({}), window, cx),
        }
    }

    pub(super) fn click_manager_row(
        &mut self,
        pane: &str,
        index: usize,
        double: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let call = nanobug::commands::Call::user(nanobug::commands::Source::Pointer);
        let selected = self.execute_command(
            "plugins.select",
            json!({"pane":pane,"index":index}),
            call,
            window,
            cx,
        );
        if !matches!(selected.into_ready(), Some(Ok(_))) {
            return;
        }
        let button = if pane == "detail" {
            let view = self.plugin_manager_view();
            if view.market_index().is_some() {
                return;
            }
            view.rows().get(index).is_some_and(|row| {
                matches!(row.target, Target::ToggleModules | Target::RetryModule(_))
            })
        } else {
            false
        };
        if button != double && self.manager_can_activate() {
            self.manager_command("plugins.activate", json!({}), window, cx);
        }
    }
}
