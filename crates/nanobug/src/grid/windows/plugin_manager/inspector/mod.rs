//! The two panes share a source selection but own independent viewports.
mod overview;
mod render;
mod scroll;
mod summary;
pub(super) use scroll::PaneWheel;

use super::{
    Detail, ManagerView, ManagerWindow, Page,
    layout::ListLayout,
    rows::{self, Row, Target},
    view::VisibleRows,
};
use crate::{
    grid::render::Rect,
    ui::components::{grid_list::GridList, grid_shortcut::GridShortcut, grid_view::GridView},
};
use nanobug::{
    animation::scroll::ScrollInput,
    i18n,
    plugins::{
        package::{Readme, Readmes},
        session::{Action, CatalogEntry},
    },
};
use std::sync::Arc;

#[derive(Default)]
pub(in crate::grid) struct Inspector {
    pub(in crate::grid) scroll: GridView,
    wheel: PaneWheel,
    pub(in crate::grid) review: Option<u64>,
    overview: overview::Overview,
    pub(super) modules: rows::modules::Disclosure,
    owner: Option<(String, Detail, String)>,
    pub(in crate::grid) preview: Option<(Arc<Vec<CatalogEntry>>, usize, Readmes)>,
}

// Registration, default mnemonics and labels share one declaration per action.
macro_rules! browser_actions {
    ($($action:ident => $id:literal, $title:literal;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(in crate::grid) enum BrowserAction { $($action),+ }

        impl BrowserAction {
            pub(in crate::grid) const ALL: [Self; [$($id),+].len()] = [$(Self::$action),+];

            pub(in crate::grid) fn id(self) -> &'static str {
                match self { $(Self::$action => $id),+ }
            }

            pub(in crate::grid) fn title(self) -> &'static str {
                match self { $(Self::$action => $title),+ }
            }
        }
    };
}

browser_actions! {
    Zip => "plugins.choose_zip", "plugin_manager.local_zip";
    Commands => "plugins.commands", "plugin_manager.action_commands";
    Settings => "plugins.settings", "plugin_manager.action_settings";
    Enable => "plugins.enable", "plugin_manager.action_enable";
    Disable => "plugins.disable", "plugin_manager.action_disable";
    Retry => "plugins.retry", "plugin_manager.action_retry";
    Uninstall => "plugins.uninstall", "plugin_manager.action_uninstall";
    Install => "plugins.install", "plugin_manager.action_install";
    Update => "plugins.update", "plugin_manager.action_update";
}

impl ManagerView<'_> {
    fn action_shortcut(&self, action: BrowserAction) -> GridShortcut<'static> {
        let key = self
            .presentation
            .keys
            .actions
            .iter()
            .flatten()
            .find_map(|(bound, key)| (*bound == action).then_some(key.as_str()));
        GridShortcut::assigned_label(i18n::text(action.title()), key)
    }
}

pub(in crate::grid) enum BrowserHit {
    Filter,
    Action(BrowserAction),
    Detail(Detail),
    Row(usize),
    DetailRow(usize),
    Focus,
    Source(usize),
    Blocked,
}

impl Detail {
    pub(in crate::grid) const BROWSER: [Self; 4] =
        [Self::Overview, Self::Rules, Self::Logs, Self::Info];
    pub(super) fn titles() -> [&'static str; 4] {
        [
            "plugin_manager.overview",
            "plugin_manager.rules",
            "plugin_manager.logs",
            "plugin_manager.info",
        ]
        .map(i18n::text)
    }
    pub(in crate::grid) fn browser_tab(self) -> Option<usize> {
        Self::BROWSER.iter().position(|page| *page == self)
    }
}

impl ManagerWindow {
    pub(in crate::grid) fn source_selection(&self) -> usize {
        if self.detail.is_some() {
            self.list_selection
        } else {
            self.selection
        }
    }

    pub(in crate::grid) fn focus_source(&mut self) {
        if self.detail.take().is_some() {
            self.selection = self.list_selection;
        }
    }

    pub(in crate::grid) fn focus_detail(&mut self, namespace: String, page: Detail) {
        if self.detail.as_ref() != Some(&namespace) || self.detail_page != page {
            self.list_selection = self.source_selection();
            self.detail = Some(namespace);
            self.detail_page = page;
            self.selection = 0;
        }
    }

    pub(in crate::grid) fn advance_browser(&mut self, state: BrowserState, now: f64) {
        let BrowserState {
            source_count,
            source_height,
            owner,
            count,
            height,
            document,
        } = state;
        self.reconcile_result_selection();
        // A refresh can remove the selected package. Do not dispatch an old detail action
        // against the next row which has taken its place.
        if self.inspector.review.is_none()
            && self.detail.is_some()
            && self.detail.as_ref() != owner.as_ref().map(|(namespace, _, _)| namespace)
        {
            self.focus_source_overview();
        }
        let selected = self.source_selection().min(source_count.saturating_sub(1));
        if self.detail.is_some() {
            self.list_selection = selected;
        } else {
            self.selection = selected;
        }
        if self.offset != self.list_scroll.y().target() {
            self.source_wheel = PaneWheel::default();
            self.list_scroll.y_mut().follow(
                self.offset as f32,
                source_count.saturating_sub(source_height),
                false,
                now,
            );
        }
        self.source_wheel.advance(
            &mut self.list_scroll,
            source_count,
            source_height,
            Some(selected),
            now,
        );
        self.offset = self.list_scroll.y().target();
        if self.inspector.owner != owner {
            self.inspector.owner = owner;
            self.inspector.wheel = PaneWheel::default();
            self.inspector.scroll.y_mut().snap(0, now);
        }
        let row = if document {
            None
        } else if self.detail.is_some() {
            self.selection = self.selection.min(count.saturating_sub(1));
            Some(self.selection)
        } else {
            Some(0)
        };
        self.inspector
            .wheel
            .advance(&mut self.inspector.scroll, count, height, row, now);
    }
}

pub(in crate::grid) struct BrowserState {
    source_count: usize,
    source_height: usize,
    owner: Option<(String, Detail, String)>,
    pub(in crate::grid) count: usize,
    pub(in crate::grid) height: usize,
    pub(in crate::grid) document: bool,
}

impl BrowserState {
    pub(in crate::grid) fn move_by(&self, manager: &mut ManagerWindow, delta: isize, now: f64) {
        manager.inspector.wheel = PaneWheel::default();
        if self.document {
            let axis = manager.inspector.scroll.y_mut();
            let target = axis
                .target()
                .saturating_add_signed(delta)
                .min(self.count.saturating_sub(self.height));
            axis.track_rows(
                ScrollInput::Position(target),
                None,
                self.height,
                self.count,
                now,
            );
        } else {
            manager.selection = GridList::moved(manager.selection, delta, self.count);
        }
    }
}

/// Share one immutable projection across measurement, decorations and both retained layers.
#[derive(Default)]
pub(in crate::grid) struct BrowserFrame {
    package: std::cell::OnceCell<Option<Package>>,
    rows: std::cell::OnceCell<Vec<Row>>,
}

struct Package {
    namespace: String,
    name: String,
    version: String,
    description: String,
    status: &'static str,
    actions: Vec<BrowserAction>,
    docs: Readmes,
    market: bool,
}

impl ManagerView<'_> {
    pub(in crate::grid) fn source_rows(&self) -> VisibleRows<'_> {
        VisibleRows::Cached(self.manager.list.rows(&self.data))
    }

    pub(in crate::grid) fn reading_review(&self) -> bool {
        self.data
            .view
            .review
            .as_ref()
            .is_some_and(|review| self.manager.inspector.review == Some(review.token))
    }

    pub(in crate::grid) fn market_index(&self) -> Option<usize> {
        if self.manager.page != Page::Marketplace || self.data.view.review.is_some() {
            return None;
        }
        let rows = self.source_rows();
        let row = rows.get(rows.selected(self.manager.source_selection()))?;
        let Target::Action(Action::InspectCatalog(entry)) = &row.target else {
            return None;
        };
        self.data.view.catalog.iter().position(|candidate| {
            candidate.identity == entry.identity
                && candidate.version == entry.version
                && candidate.zip == entry.zip
        })
    }

    fn package(&self) -> Option<&Package> {
        self.browser
            .package
            .get_or_init(|| self.selected_package())
            .as_ref()
    }
    fn selected_package(&self) -> Option<Package> {
        use BrowserAction::*;
        let view = self.data.view;
        if let Some(review) = &view.review
            && self.reading_review()
        {
            let manifest = &review.manifest;
            return Some(Package {
                namespace: manifest.identity().namespace(),
                name: manifest.display(i18n::locale().tag()).0.into(),
                version: manifest.version.to_string(),
                description: manifest.display(i18n::locale().tag()).1.into(),
                status: "",
                actions: vec![],
                docs: review.readmes.clone(),
                market: false,
            });
        }
        let rows = self.source_rows();
        let row = rows.get(rows.selected(self.manager.source_selection()))?;
        let mut result = Package {
            namespace: String::new(),
            name: row.label.clone(),
            description: row.description.clone(),
            version: row
                .package
                .as_ref()
                .map_or_else(String::new, |p| p.version.clone()),
            status: "",
            actions: Vec::new(),
            docs: Readmes::default(),
            market: false,
        };
        match &row.target {
            Target::Details(id) => {
                result.namespace = id.clone();
                if let Some(record) = view
                    .installed
                    .iter()
                    .find(|r| r.release.manifest.identity().namespace() == *id)
                {
                    result.docs = record.release.readmes.clone();
                    result.status = i18n::text(if record.enabled {
                        "plugin_manager.active_state"
                    } else {
                        "plugin_manager.inactive_state"
                    });
                    result.actions = vec![
                        Settings,
                        if record.enabled { Disable } else { Enable },
                        Retry,
                        Uninstall,
                    ];
                }
            }
            Target::Action(Action::InspectCatalog(entry)) => {
                result.namespace = entry.identity.namespace();
                result.market = true;
                result.status = row.package.as_ref().map_or("", |column| column.status);
                let update = view
                    .installed
                    .iter()
                    .any(|r| r.release.manifest.identity() == entry.identity);
                result.actions.push(if update { Update } else { Install });
                if let Some((catalog, index, docs)) = &self.manager.inspector.preview
                    && Arc::ptr_eq(catalog, &view.catalog)
                    && self.market_index() == Some(*index)
                {
                    result.docs = docs.clone();
                }
            }
            _ => return None,
        }
        Some(result)
    }

    pub(in crate::grid) fn browser_namespace(&self) -> Option<String> {
        Some(self.package()?.namespace.clone())
    }

    fn document<'a>(&self, package: &'a Package) -> Option<&'a Readme> {
        if self.page() != Detail::Overview {
            return None;
        }
        package.docs.select(i18n::locale().tag())
    }

    #[cfg(all(test, windows))]
    pub(in crate::grid) fn readme_filename(&self) -> Option<String> {
        self.document(self.package()?)
            .map(|doc| doc.filename.clone())
    }

    fn page(&self) -> Detail {
        if self.reading_review()
            || self
                .package()
                .is_some_and(|p| p.market || p.actions.is_empty())
        {
            Detail::Overview
        } else {
            self.manager.detail_page
        }
    }

    fn body_rows(&self, package: &Package) -> &[Row] {
        self.browser.rows.get_or_init(|| self.build_rows(package))
    }
    fn build_rows(&self, package: &Package) -> Vec<Row> {
        if package.market {
            return Vec::new();
        }
        rows::details(&self.data, &package.namespace, self.page())
    }

    pub(in crate::grid) fn browser_state(&self, area: Rect) -> BrowserState {
        let layout = self.plugin_list_layout(area);
        self.inspector_state(&layout)
    }
    fn inspector_state(&self, layout: &ListLayout) -> BrowserState {
        let package = self.package();
        let body = self.body_area(layout);
        let doc = package.as_ref().and_then(|p| self.document(p));
        let count = if let Some(doc) = doc {
            self.manager.inspector.overview.rows(&doc.markdown)
        } else {
            package.as_ref().map_or(0, |p| self.body_rows(p).len())
        };
        let owner = package.as_ref().map(|p| {
            (
                p.namespace.clone(),
                self.page(),
                doc.map_or_else(String::new, |d| d.filename.clone()),
            )
        });
        BrowserState {
            source_count: self.source_rows().len(),
            source_height: layout.entries.h,
            owner,
            count,
            height: body.h,
            document: doc.is_some(),
        }
    }

    pub(in crate::grid) fn allows_browser_action(&self, action: BrowserAction) -> bool {
        self.uses_plugin_list_layout()
            && !self.reading_review()
            && (matches!(action, BrowserAction::Commands | BrowserAction::Zip)
                || self
                    .package()
                    .is_some_and(|package| package.actions.contains(&action)))
    }

    pub(in crate::grid) fn allows_detail(&self, index: usize) -> bool {
        !self.reading_review()
            && self.package().is_some_and(|package| {
                index == 0
                    || index < Detail::BROWSER.len()
                        && !package.market
                        && !package.actions.is_empty()
            })
    }
}
