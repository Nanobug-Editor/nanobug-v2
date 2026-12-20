//! Dispatch mouse and keyboard through the same plugin browser commands.
use super::*;
use crate::grid::windows::plugin_manager::{BrowserAction, BrowserHit};
use nanobug::plugins::package::Readmes;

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

    fn focus_inspector(&mut self, page: Detail) -> bool {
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

    pub(super) fn browser_input(
        &mut self,
        raw: &str,
        printable: &str,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let view = self.plugin_manager_view();
        if !view.uses_plugin_list_layout() {
            return false;
        }
        let review = view.reading_review();
        let manager = &self.plugins.manager;
        let key = if printable.is_empty() { raw } else { printable };
        if let Some(hit) = view.browser_key(key) {
            if !held {
                self.dispatch_browser(hit, false, window, cx)
            }
            return true;
        }
        if manager.detail.is_some() || review {
            let height = || view.browser_state(self.plugin_manager_area()).height.max(1) as isize;
            let delta = match raw {
                "j" | "down" => Some(1),
                "k" | "up" => Some(-1),
                "home" => Some(isize::MIN),
                "end" => Some(isize::MAX),
                "pageup" => Some(-height()),
                "pagedown" => Some(height()),
                _ => None,
            };
            if let Some(delta) = delta {
                self.move_inspector(delta);
                return true;
            }
        }
        if review {
            if !held && matches!(raw, "q" | "escape" | "enter" | "3") {
                self.plugins.manager.inspector.review = None;
            }
            return true;
        }
        match key {
            "1" | "2" => {
                if !held {
                    self.dispatch_browser(
                        BrowserHit::Source((key.as_bytes()[0] - b'1') as usize),
                        false,
                        window,
                        cx,
                    )
                }
            }
            "tab" => {
                if !held {
                    if manager.detail.is_some() {
                        self.plugins.manager.focus_source();
                    } else {
                        self.focus_inspector(self.plugins.manager.detail_page);
                    }
                }
            }
            "/" => {
                if !held {
                    self.plugins.manager.open_search();
                }
            }
            "escape" if !manager.search.is_empty() => {
                if !held {
                    self.plugins.manager.focus_source();
                    self.plugins.manager.apply_search(String::new());
                }
            }
            "b" if self.plugins.view.development => {
                if !held {
                    self.plugins.manager.focus_source();
                    self.plugins.manager.prompt =
                        Some(Input::new(Prompt::Development, String::new()));
                }
            }
            "enter" if manager.detail.is_some() => {
                if held {
                    return true;
                }
                if let Some(index) = view.market_index() {
                    self.plugins.send(Action::InspectCatalog(
                        self.plugins.view.catalog[index].clone(),
                    ));
                } else if !view.browser_state(self.plugin_manager_area()).document {
                    self.plugin_activate(window, cx);
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn dispatch_browser(
        &mut self,
        hit: BrowserHit,
        double: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use BrowserAction::*;
        match hit {
            BrowserHit::Blocked => {}
            BrowserHit::Filter => self.plugins.manager.open_search(),
            BrowserHit::Source(index) => {
                self.plugins.manager.focus_source();
                self.plugins.manager.detail_page = Detail::Overview;
                self.plugin_tab(index as u8);
            }
            BrowserHit::Row(index) => {
                self.plugins.manager.focus_source();
                self.plugins.manager.selection = index;
                if double {
                    self.plugin_activate(window, cx);
                }
            }
            BrowserHit::Detail(page) => {
                self.focus_inspector(page);
            }
            BrowserHit::Focus => {
                self.focus_inspector(self.plugins.manager.detail_page);
            }
            BrowserHit::DetailRow(index) => {
                if self.focus_inspector(self.plugins.manager.detail_page) {
                    self.plugins.manager.selection = index;
                    let view = self.plugin_manager_view();
                    let button = view.rows().get(index).is_some_and(|row| {
                        matches!(row.target, Target::ToggleModules | Target::RetryModule(_))
                    });
                    // Buttons fire on the first click. Other rows open on the second.
                    let activate = if button { !double } else { double };
                    if activate && view.market_index().is_none() {
                        self.plugin_activate(window, cx);
                    }
                }
            }
            BrowserHit::Action(Zip) => self.choose_plugin_zip(window, cx),
            BrowserHit::Action(Commands) => {
                let context = self.plugin_command_context();
                let ui = &mut self.plugins;
                ui.manager.open_commands(&ui.view, ui.active, context);
            }
            BrowserHit::Action(Install | Update) => {
                if let Some(index) = self.plugin_manager_view().market_index() {
                    self.plugins.send(Action::InspectCatalog(
                        self.plugins.view.catalog[index].clone(),
                    ));
                }
            }
            BrowserHit::Action(action) => {
                let Some(namespace) = self.plugin_manager_view().browser_namespace() else {
                    return;
                };
                match action {
                    Settings => {
                        self.plugins
                            .manager
                            .focus_detail(namespace, Detail::Settings);
                        self.plugins.manager.offset = 0;
                    }
                    Enable | Disable => {
                        self.plugins
                            .send(Action::SetEnabled(namespace, action == Enable));
                    }
                    Retry => {
                        self.plugins.send(Action::Retry(namespace));
                    }
                    Uninstall => {
                        self.plugins.manager.confirm_remove = Some(namespace);
                    }
                    _ => unreachable!(),
                }
            }
        }
    }
}
