//! Result caching belongs to the manager, independently of its caret and smooth viewport.
use super::{
    Page,
    rows::{self, Row, RowContext, Target},
};
use crate::ui::components::grid_list::GridList;
use crate::ui::update::{HostPaint, ListFrame, ListPublication, list_identity};
use nanobug::{
    i18n,
    plugins::session::{Action, View},
};
use std::{cell::RefCell, sync::Arc};

#[derive(Default)]
pub(super) struct ListCache {
    inner: RefCell<Cache>,
}
#[derive(Default)]
struct Cache {
    key: Option<Key>,
    publication: ListPublication<Row>,
    pending_selection: Option<(usize, usize)>,
}
struct Key {
    view: Arc<View>,
    query: String,
    page: Page,
    retained: bool,
    locale: i18n::Locale,
}
impl Key {
    fn matches(&self, ui: &RowContext<'_>) -> bool {
        Arc::ptr_eq(&self.view.installed, &ui.view.installed)
            && Arc::ptr_eq(&self.view.catalog, &ui.view.catalog)
            && Arc::ptr_eq(&self.view.retained, &ui.view.retained)
            && self.view.core_only == ui.view.core_only
            && self.view.development == ui.view.development
            && self.query == ui.manager.search
            && self.page == ui.manager.page
            && self.retained == ui.manager.retained_open
            && self.locale == i18n::locale()
    }
}
impl ListCache {
    pub fn rows(&self, ui: &RowContext<'_>) -> Arc<ListFrame<Row>> {
        let selection = ui.manager.source_selection();
        let mut cache = self.inner.borrow_mut();
        if cache.key.as_ref().is_none_or(|key| !key.matches(ui)) {
            let preserve = cache
                .key
                .as_ref()
                .is_some_and(|key| key.page == ui.manager.page && key.query == ui.manager.search);
            let rows = rows::source(ui)
                .into_iter()
                .enumerate()
                .map(|(index, row)| {
                    let id = match &row.target {
                        Target::Details(namespace) => format!("package:{namespace}"),
                        Target::Action(Action::InspectCatalog(entry)) => {
                            format!("package:{}", entry.identity.namespace())
                        }
                        Target::Retained => "retained".into(),
                        _ => format!("action:{index}:{}", row.label),
                    };
                    (list_identity(id), row)
                })
                .collect();
            // Actions may include a newer package source even when their displayed label is equal.
            let selected = cache.publication.replace(rows, selection, |_, _| false);
            if preserve && selected != selection {
                cache.pending_selection = Some((selection, selected));
            } else {
                cache.pending_selection = None;
            }
            cache.key = Some(Key {
                view: ui.view.clone(),
                query: ui.manager.search.clone(),
                page: ui.manager.page,
                retained: ui.manager.retained_open,
                locale: i18n::locale(),
            });
        }
        let selected = cache
            .pending_selection
            .filter(|(before, _)| *before == selection)
            .map_or(selection, |(_, after)| after);
        cache.publication.frame(selected)
    }
    pub fn begin_frame(&self) -> Option<HostPaint<ListFrame<Row>>> {
        self.inner.borrow().publication.begin_frame()
    }
    pub fn take_selection(&self, current: usize) -> usize {
        self.inner
            .borrow_mut()
            .pending_selection
            .take()
            .filter(|(before, _)| *before == current)
            .map_or(current, |(_, after)| after)
    }
}
impl super::ManagerWindow {
    /// Resolve the selected package without constructing labels or querying command availability.
    pub(in crate::grid) fn selected_namespace(&self, ui: &RowContext<'_>) -> Option<String> {
        if let Some(namespace) = &self.detail {
            return Some(namespace.clone());
        }
        let list = self.list.rows(ui);
        match &list.rows.values.get(list.selected)?.target {
            Target::Details(namespace) => Some(namespace.clone()),
            Target::Action(Action::InspectCatalog(entry)) => Some(entry.identity.namespace()),
            _ => None,
        }
    }

    pub(in crate::grid) fn reconcile_result_selection(&mut self) {
        if self.showing_commands() {
            return;
        }
        if self.detail.is_some() {
            self.list_selection = self.list.take_selection(self.list_selection);
        } else {
            self.selection = self.list.take_selection(self.selection);
        }
    }

    /// Follow selection after applying any restored viewport in a single-column list.
    pub(in crate::grid) fn advance_list(&mut self, count: usize, height: usize, now: f64) {
        self.reconcile_result_selection();
        if self.offset != self.list_scroll.y().target() {
            self.list_scroll.y_mut().follow(
                self.offset as f32,
                count.saturating_sub(height),
                false,
                now,
            );
        }
        GridList::follow(&mut self.list_scroll, count, height, self.selection, now);
        self.offset = self.list_scroll.y().target();
    }

    pub(in crate::grid) fn begin_list_frame(&self) -> Option<HostPaint<ListFrame<Row>>> {
        self.list.begin_frame()
    }
}
