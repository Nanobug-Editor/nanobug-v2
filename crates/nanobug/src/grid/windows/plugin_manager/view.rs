//! Derive manager frames and hit-test geometry from one immutable presentation.

use super::{
    Detail, ManagerWindow, Prompt, RemovalTarget, comparison,
    layout::*,
    rows::{self, Row, RowContext},
};
use crate::ui::components::grid_list::GridList;
use crate::{
    grid::render::{Frame, OutlineStyle, Rect},
    ui::{
        components::grid_tab_bar::TitleTabs,
        ime::Composition,
        text::{TextSpacing, UNITS_PER_COLUMN},
        theme::{ACCENT, GOLD, MUTED, TEXT},
    },
};
use nanobug::filesystem::display_path;
use nanobug::{i18n, plugins::session::DocumentSyntax, vim::InputMappings};
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

/// Row of the four plugin detail tabs, below the scope or prompt row.
const DETAIL_TABS_ROW: usize = 2;

/// Editor-side operations supply only their visible content, without exposing task state.
pub(in crate::grid) struct Presentation {
    /// Optional title of a host operation that takes precedence over package browsing.
    pub title: Option<String>,
    /// Prepared operation rows, or ordinary package rows when absent.
    pub rows: Option<Vec<Row>>,
    /// Document results reserve the description frame and have no package tabs.
    pub document_list: bool,
    /// Feedback shown when a browser or operation has no visible rows.
    pub empty_label: &'static str,
    /// Resolved command bindings shown in the shortcuts page.
    pub bindings: Vec<String>,
    pub keys: ManagerKeys,
}

#[derive(Default)]
pub(in crate::grid) struct ManagerKeys {
    pub actions: [Option<(super::BrowserAction, String)>; super::BrowserAction::ALL.len()],
    pub sources: [Option<String>; 2],
    pub details: [Option<String>; 4],
    pub prompt: [Option<String>; 2],
    pub activate: Option<String>,
    pub footer: Vec<(&'static str, String)>,
    /// Show alternate completion keys only when every action still fits.
    pub expanded_footer: Vec<(&'static str, String)>,
    /// Secondary dialogs have a hint row of their own below the two description lines.
    pub show_dialog_hints: bool,
    pub help: Vec<(&'static str, String)>,
    pub readme: Option<String>,
    pub pages: [Option<String>; 2],
}

/// One source for drawing, caret placement, scrolling and pointer hit testing.
pub(in crate::grid) struct ManagerView<'a> {
    pub(in crate::grid) browser: super::inspector::BrowserFrame,
    /// Local navigation and input state used by all geometry calculations.
    pub manager: &'a ManagerWindow,
    /// Read-only package, project and document data.
    pub data: RowContext<'a>,
    /// Only apply a preview result to the exact immutable README it was requested for.
    pub readme_syntax: Option<(&'a Arc<str>, &'a Arc<DocumentSyntax>)>,
    pub mappings: &'a InputMappings,
    /// Native preedit displayed without committing it to the prompt.
    pub composition: &'a Composition,
    /// Shared character measurement for rendering and hit testing.
    pub spacing: &'a TextSpacing,
    /// Host operation content prepared without exposing workspace state.
    pub presentation: Presentation,
}

/// Ordinary browser rows are derived lazily; operation rows are already prepared by the host.
pub(in crate::grid) enum VisibleRows<'a> {
    Browser(Vec<Row>),
    Cached(std::sync::Arc<crate::ui::update::ListFrame<Row>>),
    Operation(&'a [Row]),
}
impl VisibleRows<'_> {
    pub fn len(&self) -> usize {
        match self {
            Self::Browser(rows) => rows.len(),
            Self::Operation(rows) => rows.len(),
            Self::Cached(frame) => frame.rows.values.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn get(&self, index: usize) -> Option<&Row> {
        match self {
            Self::Browser(rows) => rows.get(index),
            Self::Operation(rows) => rows.get(index),
            Self::Cached(frame) => frame.rows.values.get(index).map(AsRef::as_ref),
        }
    }
    pub fn selected(&self, fallback: usize) -> usize {
        match self {
            Self::Cached(frame) => frame.selected,
            _ => fallback.min(self.len().saturating_sub(1)),
        }
    }
}
impl std::ops::Index<usize> for VisibleRows<'_> {
    type Output = Row;
    fn index(&self, index: usize) -> &Row {
        self.get(index).expect("visible result row")
    }
}

impl ManagerView<'_> {
    pub(in crate::grid) fn into_action_rows(self) -> Vec<Row> {
        self.presentation
            .rows
            .unwrap_or_else(|| rows::build(&self.data))
    }

    /// Measure the detail tabs for both painting and pointer input in `area`.
    fn detail_tabs(&self, area: Rect) -> Option<TitleTabs<4>> {
        if self.manager.detail.is_none()
            || self.manager.commands.is_some()
            || self.presentation.document_list
            || area.h <= DETAIL_TABS_ROW
        {
            return None;
        }
        Some(TitleTabs::assigned(
            2..area.w.saturating_sub(2),
            Detail::titles(),
            false,
            self.spacing,
            &self.presentation.keys.details,
        ))
    }

    /// Resolve a frame-local pointer target on the current list or detail titles.
    pub(in crate::grid) fn tab_at(
        &self,
        area: Rect,
        (column, row): (usize, usize),
    ) -> Option<usize> {
        if self.uses_plugin_list_layout() {
            let layout = self.plugin_list_layout(area);
            if self.shows_source_list(&layout) && row == layout.list.y && layout.list.h >= 2 {
                return layout.tabs(self.manager, self.spacing).tab_at(column);
            }
            return None;
        }
        if row == DETAIL_TABS_ROW {
            return self.detail_tabs(area)?.tab_at(column);
        }
        None
    }

    /// Paint the visible `tabs` and dividers on `row`, returning the trailing edge.
    pub(super) fn draw_tabs<const N: usize>(
        &self,
        frame: &mut Frame,
        row: usize,
        tabs: TitleTabs<N>,
        selected: usize,
    ) -> Option<usize> {
        let mut end = None;
        for (index, label, columns) in tabs.visible() {
            if let Some(previous) = end {
                frame.title_separator(
                    row,
                    previous..previous + tabs.separator_columns(),
                    MUTED,
                    self.spacing,
                );
            }
            let ink = if index == selected { ACCENT } else { MUTED };
            end = Some(if let Some(shortcut) = tabs.shortcut(index) {
                shortcut.draw(frame, row, columns, ink, self.spacing)
            } else {
                frame.label(row, columns, label, ink, self.spacing)
            });
        }
        end
    }

    pub(in crate::grid) fn rows(&self) -> VisibleRows<'_> {
        if self.presentation.rows.is_none()
            && let Some(menu) = &self.manager.commands
        {
            return VisibleRows::Operation(&menu.rows);
        }
        match &self.presentation.rows {
            Some(rows) => VisibleRows::Operation(rows),
            None if self.manager.detail.is_some() || self.data.view.waiting_for_operations => {
                VisibleRows::Browser(rows::build(&self.data))
            }
            None => self.source_rows(),
        }
    }
    pub(in crate::grid) fn plugin_prompt_text(&self, columns: usize) -> (String, String) {
        let Some(input) = &self.manager.prompt else {
            return (String::new(), String::new());
        };
        let label = match &input.kind {
            Prompt::Search => "/ ",
            Prompt::Development => i18n::text("plugin_manager.prompt_build"),
            Prompt::DevSource { .. } => i18n::text("plugin_manager.prompt_cargo"),
            Prompt::Rule { .. } => i18n::text("plugin_manager.prompt_rule"),
            Prompt::Setting { .. } => i18n::text("plugin_manager.prompt_value"),
            Prompt::Credential { .. } => i18n::text("plugin_manager.prompt_credential"),
            Prompt::ExportDraft => i18n::text("plugin_manager.prompt_export"),
        };
        if let Prompt::Credential { value, .. } = &input.kind {
            let count = value
                .graphemes(true)
                .count()
                .min(columns.saturating_sub(self.spacing.columns(label) + 1));
            return (label.into(), "•".repeat(count));
        }
        let content = input.value.rsplit('\n').next().unwrap_or_default();
        (
            label.into(),
            tail(
                content,
                columns.saturating_sub(self.spacing.columns(label) + 1),
            ),
        )
    }

    /// Compose the manager's content and frame decorations within `area`.
    pub(in crate::grid) fn manager_frame(&self, area: Rect) -> (Frame, Option<(Rect, Frame)>) {
        let manager = &self.manager;
        if self.uses_plugin_list_layout() {
            let mut frame = Frame::new(area.w, area.h);
            let layout = self.plugin_list_layout(area);
            let body = self.draw_plugin_list(&mut frame, &layout);
            return (
                frame,
                self.shows_source_list(&layout)
                    .then_some((layout.entries, body)),
            );
        }
        let manifest = rows::manifest(&self.data);
        let title = if let Some(title) = &self.presentation.title {
            title.clone()
        } else if manager.help {
            i18n::text("plugin_manager.shortcuts").into()
        } else if self.data.view.review.is_some() {
            i18n::text("plugin_manager.install").into()
        } else if let Some(target) = &manager.confirm_remove {
            i18n::text(match target {
                RemovalTarget::Package { .. } => "plugin_manager.uninstall",
                RemovalTarget::Credential(_) => "plugin_manager.remove_credential",
                RemovalTarget::Cleanup(_) => "plugin_manager.cleanup_apply",
            })
            .into()
        } else if manager.showing_commands() {
            i18n::text("plugin_manager.commands").into()
        } else if let Some(preview) = self.comparison_preview() {
            i18n::text(preview.source.title()).into()
        } else {
            manifest.map_or_else(
                || i18n::text("plugin_manager.title").into(),
                |manifest| {
                    i18n::format(
                        "plugin_manager.details",
                        &[("name", &manifest.display(i18n::locale().tag()).0)],
                    )
                },
            )
        };
        let mut frame = Frame::with_title(area, true, false, |frame, columns, ink| {
            frame.label(0, columns, &title, ink, self.spacing)
        });
        let right = area.w.saturating_sub(2);
        let document_list = self.presentation.document_list;
        if manager.help {
            let help = &self.presentation.keys.help;
            for (index, (line, key)) in help.iter().take(area.h.saturating_sub(2)).enumerate() {
                let slot = right.min(2 + self.spacing.columns(key).max(15));
                frame.label(index + 1, 2..slot, key, GOLD, self.spacing);
                frame.label(
                    index + 1,
                    (slot + 1).min(right)..right,
                    i18n::text(line),
                    TEXT,
                    self.spacing,
                );
            }
            for (index, binding) in self
                .presentation
                .bindings
                .iter()
                .enumerate()
                .take(area.h.saturating_sub(help.len() + 2))
            {
                frame.label(
                    help.len() + index + 1,
                    2..right,
                    binding,
                    TEXT,
                    self.spacing,
                );
            }
            return (frame, None);
        }
        if let Some(review) = &self.data.view.review {
            frame.label(
                1,
                2..right,
                &format!(
                    "{}  {}  ({})",
                    review.manifest.display(i18n::locale().tag()).0,
                    review.manifest.version,
                    review.manifest.id
                ),
                TEXT,
                self.spacing,
            );
            frame.label(
                3,
                2..right,
                if review.additional.is_empty() && review.additional_rule_paths.is_empty() {
                    i18n::text("plugin_manager.no_new_permissions")
                } else {
                    i18n::text("plugin_manager.allow_permissions")
                },
                GOLD,
                self.spacing,
            );
            let (pages, page) = self.install_review_page(review, area);
            if !review.readmes.documents().is_empty()
                && let Some(key) = self.presentation.keys.readme.as_deref()
            {
                let hint = crate::ui::components::grid_key_hints::GridKeyHints::fit(
                    right.saturating_sub(2),
                    [(i18n::text("plugin_manager.review_readme"), key)],
                    self.spacing,
                );
                frame.key_hints(2, 2, &hint, (TEXT, TEXT), self.spacing);
            }
            for (row, line) in pages[page].iter().enumerate() {
                frame.label(row + 4, 2..right, line, TEXT, self.spacing);
            }
            if pages.len() > 1 {
                frame.label(
                    area.h - 3,
                    2..right,
                    &i18n::format(
                        "plugin_manager.review_pages",
                        &[
                            ("page", &(page + 1)),
                            ("total", &(pages.len())),
                            (
                                "previous",
                                &self.presentation.keys.pages[0].as_deref().unwrap_or(""),
                            ),
                            (
                                "next",
                                &self.presentation.keys.pages[1].as_deref().unwrap_or(""),
                            ),
                        ],
                    ),
                    MUTED,
                    self.spacing,
                );
            }
            self.prompt_buttons(&mut frame, area.h - 2, right);
            if page + 1 < pages.len() {
                frame.label(
                    area.h - 2,
                    2..self.response_start(right),
                    &i18n::format(
                        "plugin_manager.review_continue",
                        &[(
                            "key",
                            &self.presentation.keys.prompt[0].as_deref().unwrap_or(""),
                        )],
                    ),
                    MUTED,
                    self.spacing,
                );
            }
            return (frame, None);
        }
        if let Some(target) = &manager.confirm_remove {
            let message = match target {
                RemovalTarget::Package { .. } => {
                    i18n::text("plugin_manager.remove_confirm").to_owned()
                }
                RemovalTarget::Credential(slot) => i18n::format(
                    "plugin_manager.remove_slot_confirm",
                    &[("slot", &slot.slot)],
                ),
                RemovalTarget::Cleanup(target) => {
                    let key = if !target.credentials {
                        "plugin_manager.cleanup_local_confirm"
                    } else if target.local {
                        "plugin_manager.cleanup_all_confirm"
                    } else {
                        "plugin_manager.cleanup_credentials_confirm"
                    };
                    i18n::format(key, &[("plugin", &target.namespace)])
                }
            };
            frame.label(2, 2..right, &message, TEXT, self.spacing);
            self.prompt_buttons(&mut frame, area.h - 2, right);
            return (frame, None);
        }
        if self.presentation.rows.is_none()
            && let Some(menu) = &manager.commands
        {
            let layer = self.draw_commands(&mut frame, area, menu);
            return (frame, Some(layer));
        }
        if manager.prompt.is_some() {
            let (label, text) = self.plugin_prompt_text(
                self.response_start(area.w.saturating_sub(2))
                    .saturating_sub(3),
            );
            let preedit = if manager
                .prompt
                .as_ref()
                .is_some_and(|input| matches!(input.kind, Prompt::Credential { .. }))
            {
                "•".repeat(self.composition.text.graphemes(true).count())
            } else {
                self.composition.text.clone()
            };
            let displayed = label + &text + &preedit;
            frame.label(
                1,
                2..self.response_start(right),
                &displayed,
                TEXT,
                self.spacing,
            );
            self.prompt_buttons(&mut frame, 1, right);
        } else if !document_list
            && matches!(
                manager.detail_page,
                Detail::Rules | Detail::Settings | Detail::Compare
            )
        {
            frame.label(
                1,
                2..right,
                self.manager.scope_label(self.data.active),
                MUTED,
                self.spacing,
            );
        }
        if let Some(tabs) = self.detail_tabs(area) {
            let selected = match manager.detail_page {
                Detail::Compare => Detail::Rules.browser_tab().unwrap(),
                Detail::Operations => Detail::Logs.browser_tab().unwrap(),
                page => page.browser_tab().unwrap_or_default(),
            };
            self.draw_tabs(&mut frame, DETAIL_TABS_ROW, tabs, selected);
        }
        let entries = secondary_list_entries(area);
        let preview = self.comparison_preview();
        let lines = preview.map(|preview| preview.lines(right.saturating_sub(2), self.spacing));
        let rows = if preview.is_some() {
            VisibleRows::Operation(&[])
        } else {
            self.rows()
        };
        let count = lines.as_ref().map_or(rows.len(), |lines| lines.len());
        let selected = manager.selection.min(count.saturating_sub(1));
        let visible = self.plugin_list(entries.h, count).range();
        let offset = visible.start;
        let mut body = Frame::viewport(entries.w, entries.h + 1, offset);
        body.hide_theme_background();
        for index in visible {
            let text = match (preview, &lines) {
                (Some(preview), Some(lines)) => preview.line(lines[index].clone()),
                _ => &rows[index].label,
            };
            if preview.is_none() && rows[index].disabled {
                body.styled_label(
                    index - offset,
                    0..entries.w,
                    text,
                    TEXT,
                    self.spacing,
                    crate::grid::render::LabelStyle::Dimmed,
                );
                continue;
            }
            body.label(
                index - offset,
                0..entries.w,
                text,
                if index == selected { ACCENT } else { TEXT },
                self.spacing,
            );
        }
        if count == 0 {
            body.label(
                0,
                0..entries.w,
                self.presentation.empty_label,
                MUTED,
                self.spacing,
            );
        }
        let position = preview.map(|_| {
            i18n::format(
                "plugin_manager.compare_position",
                &[("current", &(selected + 1)), ("total", &count)],
            )
        });
        let description = position
            .as_deref()
            .or_else(|| rows.get(selected).map(|row| row.description.as_str()))
            .unwrap_or_default();
        let description_area = secondary_description(area);
        if document_list {
            frame.outline(description_area, MUTED, OutlineStyle::DashedSquare, []);
        }
        for (index, line) in wrap_description(description, right.saturating_sub(3), self.spacing)
            .into_iter()
            .enumerate()
        {
            frame.label(
                description_area.y + 1 + index,
                3..right,
                &line,
                if document_list { MUTED } else { TEXT },
                self.spacing,
            );
        }
        if self.presentation.keys.show_dialog_hints && area.h >= 6 {
            self.draw_plugin_hints(&mut frame, area.h - 2, area.w);
        }
        (frame, Some((entries, body)))
    }

    /// Only show the preview while the comparison owns the manager's current focus.
    pub(in crate::grid) fn comparison_preview(&self) -> Option<&comparison::Preview> {
        if self.manager.detail_page != Detail::Compare
            || self.presentation.rows.is_some()
            || self.data.view.waiting_for_operations
        {
            return None;
        }
        self.manager.comparison.as_ref()?.preview.as_ref()
    }

    /// Count exactly the visual rows used by rendering, the cursor and pointer hit testing.
    pub(in crate::grid) fn plugin_row_count(&self, area: Rect) -> usize {
        self.comparison_preview().map_or_else(
            || self.rows().len(),
            |preview| preview.lines(area.w.saturating_sub(4), self.spacing).len(),
        )
    }

    /// The area of selectable entries below this page's fixed headings.
    pub(in crate::grid) fn entries_area(&self, area: Rect) -> Rect {
        if self.uses_plugin_list_layout() {
            self.plugin_list_layout(area).entries
        } else if self.manager.showing_commands() && self.presentation.rows.is_none() {
            Rect {
                x: 2,
                y: 2,
                w: area.w.saturating_sub(4),
                h: area.h.saturating_sub(5),
            }
        } else {
            secondary_list_entries(area)
        }
    }

    /// Resolve visible row indices for drawing, caret placement and hit testing after list changes.
    pub(in crate::grid) fn plugin_list(&self, capacity: usize, count: usize) -> GridList {
        GridList::scrolled(count, capacity, self.manager.list_scroll.y().position())
    }

    /// Draw the prompt actions on `row` using the same boundary as mouse input.
    fn prompt_buttons(&self, frame: &mut Frame, row: usize, right: usize) {
        for button in self.response_buttons(right) {
            frame.button(row, &button, TEXT, self.spacing);
        }
    }

    /// Keep every displayed permission and external path visible before granting access.
    pub(in crate::grid) fn install_review_page(
        &self,
        review: &nanobug::plugins::session::InstallReview,
        area: Rect,
    ) -> (Vec<Vec<String>>, usize) {
        let columns = area.w.saturating_sub(4).max(1) * UNITS_PER_COLUMN;
        let capacity = area.h.saturating_sub(7).max(1);
        let mut lines = Vec::new();
        for text in review
            .additional
            .iter()
            .map(|permission| rows::permission_description(*permission).to_owned())
            .chain(
                review
                    .additional_rule_paths
                    .iter()
                    .map(|path| display_path(path).into_owned()),
            )
        {
            let mut remaining = text.as_str();
            while !remaining.is_empty() {
                let end = self
                    .spacing
                    .fitting_cells(remaining, columns)
                    .last()
                    .map_or_else(
                        || {
                            remaining
                                .graphemes(true)
                                .next()
                                .expect("nonempty review line")
                                .len()
                        },
                        |cell| cell.byte + cell.text.len(),
                    );
                lines.push(remaining[..end].to_owned());
                remaining = &remaining[end..];
            }
        }
        let mut pages = lines
            .chunks(capacity)
            .map(<[String]>::to_vec)
            .collect::<Vec<_>>();
        if pages.is_empty() {
            pages.push(Vec::new());
        }
        let current = if self.manager.review_token == Some(review.token) {
            self.manager.review_page.min(pages.len() - 1)
        } else {
            0
        };
        (pages, current)
    }

    pub(in crate::grid) fn caret(&self, area: Rect) -> Option<(f32, f32, f32, bool, bool)> {
        let manager = &self.manager;
        if manager.help || manager.confirm_remove.is_some() || self.data.view.review.is_some() {
            return Some((0., 0., 1., false, false));
        }
        let layout = self
            .uses_plugin_list_layout()
            .then(|| self.plugin_list_layout(area));
        if manager.prompt.is_some() {
            let (column, row, units, visible) = if let Some(layout) = &layout {
                let text = layout.filter.text_area();
                let units = self.plugin_list_prompt(&layout.filter).caret;
                (text.x, text.y, units, text.h > 0 && text.w > 0)
            } else {
                let (label, text) = self.plugin_prompt_text(
                    self.response_start(area.w.saturating_sub(2))
                        .saturating_sub(3),
                );
                let units = self
                    .spacing
                    .cells(&(label + &text))
                    .last()
                    .map_or(0, |cell| cell.end);
                (2, 1, units, true)
            };
            return Some((
                (area.x + column) as f32 + units as f32 / UNITS_PER_COLUMN as f32,
                (area.y + row) as f32,
                1.,
                true,
                visible,
            ));
        }
        if layout.is_some() && (manager.detail.is_some() || self.reading_review()) {
            return Some((0., 0., 1., false, false));
        }
        let entries = self.entries_area(area);
        let len = self.plugin_row_count(area);
        let selected = manager.selection.min(len.saturating_sub(1));
        let list = self.plugin_list(entries.h, len);
        let visible = list.range();
        Some((
            (area.x + entries.x) as f32,
            (area.y + entries.y + selected) as f32 - list.position(),
            1.,
            false,
            visible.contains(&selected),
        ))
    }
}
