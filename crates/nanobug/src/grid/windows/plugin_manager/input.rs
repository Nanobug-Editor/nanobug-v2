//! Local page navigation and confirmed filtering for the plugin browser.
use super::{Detail, Input, ManagerWindow, Page, Prompt};
use nanobug::plugins::session::Action;

/// The workspace action required after closing a title in the plugin browser.
pub(in crate::grid) enum ListTabClose {
    /// Close the browser after its last page.
    Window,
    /// A surviving page is visible and may need data from the plugin session.
    Page(Option<Box<Action>>),
}

impl ManagerWindow {
    /// Start plugin browsing with every source title visible.
    pub(in crate::grid) fn reset_list_tabs(&mut self) {
        self.closed_list_tabs = [false; Page::ALL.len()];
    }

    /// Closed pages keep their stable numeric binding and do not appear as titles.
    pub(in crate::grid) fn list_tab_open(&self, page: Page) -> bool {
        !self.closed_list_tabs[page as usize]
    }

    /// Close `page` and select its next surviving neighbor when it was active.
    pub(in crate::grid) fn close_list_tab(&mut self, page: Page) -> ListTabClose {
        if !self.list_tab_open(page) {
            return ListTabClose::Page(None);
        }
        let index = page as usize;
        let neighbor = Page::ALL[index + 1..]
            .iter()
            .chain(Page::ALL[..index].iter().rev())
            .copied()
            .find(|&page| self.list_tab_open(page));
        let Some(neighbor) = neighbor else {
            return ListTabClose::Window;
        };
        self.closed_list_tabs[index] = true;
        let action = if self.page == page {
            self.select_tab(neighbor as u8)
        } else {
            None
        };
        ListTabClose::Page(action.map(Box::new))
    }

    /// Switch the visible tab and return any session action needed to populate it.
    pub(in crate::grid) fn select_tab(&mut self, index: u8) -> Option<Action> {
        let mut action = None;
        let manager = &mut *self;
        manager.comparison = None;
        if manager.detail.is_some() {
            manager.detail_page = *Detail::BROWSER.get(index as usize)?;
        } else {
            let page = *Page::ALL.get(index as usize)?;
            if manager.page == page || !manager.list_tab_open(page) {
                return None;
            }
            manager.source_wheel = Default::default();
            manager.page = page;
            if page == Page::Marketplace {
                action = Some(Action::OpenMarketplace);
            }
        }
        self.selection = 0;
        self.offset = 0;
        action
    }

    /// Compare against the published selection after applying any package relocation.
    pub(in crate::grid) fn select_row(&mut self, index: usize) -> bool {
        self.reconcile_result_selection();
        std::mem::replace(&mut self.selection, index) != index
    }

    /// Selecting a source tab leaves the inspector on the overview of the next package.
    pub(in crate::grid) fn focus_source_overview(&mut self) {
        self.focus_source();
        self.detail_page = Detail::Overview;
    }

    pub(in crate::grid) fn open_settings(&mut self, namespace: String) {
        self.focus_detail(namespace, Detail::Settings);
        self.offset = 0;
    }

    /// A refresh on the operations page keeps the current row and scroll position.
    pub(in crate::grid) fn open_detail_page(&mut self, page: Detail) {
        if page == Detail::Operations && self.detail_page == page {
            return;
        }
        self.detail_page = page;
        self.selection = 0;
        self.offset = 0;
        if page == Detail::Cleanup {
            self.reset_cleanup();
        }
    }

    /// Return false when the workspace should dismiss the manager itself.
    pub(in crate::grid) fn navigate_back(&mut self) -> bool {
        if self.close_commands() {
            return true;
        }
        match self.detail_page {
            Detail::Settings | Detail::Cleanup | Detail::Operations => {
                self.detail_page = Detail::Overview;
                self.selection = 0;
            }
            Detail::Compare => self.leave_comparison(),
            _ if self.detail.is_some() => {
                self.focus_source_overview();
                self.offset = 0;
            }
            _ => return false,
        }
        true
    }

    /// Navigation resumes following the selected row even if Home or End selects it again.
    pub(in crate::grid) fn move_list_selection(&mut self, delta: isize, count: usize) {
        if !self.showing_commands() {
            self.source_wheel = Default::default();
        }
        self.selection = self.moved_list_row(delta, count);
    }

    /// A wheel target uses the same boundaries as navigation, without changing focus.
    pub(in crate::grid) fn moved_list_row(&self, delta: isize, count: usize) -> usize {
        crate::ui::components::grid_list::GridList::moved(self.selection, delta, count)
    }

    /// Keep the draft in the text field until the user confirms it.
    pub(in crate::grid) fn open_search(&mut self) {
        self.focus_source();
        self.prompt = Some(Input::new(Prompt::Search, self.search.clone()));
    }

    pub(in crate::grid) fn apply_search(&mut self, query: String) {
        if self.search != query {
            self.source_wheel = Default::default();
            self.search = query;
            self.selection = 0;
            self.offset = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Closing a title preserves other pages and the last visible title owns the window close.
    #[test]
    fn closes_only_the_selected_list_title() {
        let mut manager = ManagerWindow::default();
        assert!(manager.select_tab(2).is_none());
        assert!(manager.page == Page::Installed);
        assert!(matches!(
            manager.close_list_tab(Page::Installed),
            ListTabClose::Page(Some(action)) if matches!(*action, Action::OpenMarketplace)
        ));
        assert!(manager.page == Page::Marketplace);
        assert!(matches!(
            manager.close_list_tab(Page::Marketplace),
            ListTabClose::Window
        ));
        manager.reset_list_tabs();
        assert!(
            Page::ALL
                .into_iter()
                .all(|page| manager.list_tab_open(page))
        );
    }
}
