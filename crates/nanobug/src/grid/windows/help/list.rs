//! Shortcut scopes, filter results and the logical selection in the popup.

use crate::ui::components::grid_view::GridView;

use super::catalog;
use nanobug::{animation::scroll::ScrollInput, i18n};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// Catalog currently displayed in the popup.
#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::grid) enum Scope {
    Vim,
    /// Bindings of the pane that opened help.
    Window,
    /// Shared workspace bindings.
    Global,
}

/// A browsing session over the opening pane's shortcuts and the global shortcuts.
pub(in crate::grid) struct HelpList {
    /// Localized snapshots built once per open, including active plugin bindings.
    catalogs: [Vec<(String, String)>; 3],
    defaults: Option<[Vec<(String, String)>; 3]>,
    /// Translation key of that window's help title.
    title: &'static str,
    /// Current source of shortcut rows.
    scope: Scope,
    /// Byte ranges in the original row, keeping separators identifiable across wraps.
    pub(super) lines: Vec<(Range<usize>, Range<usize>)>,
    starts: Vec<usize>,
    width: Option<usize>,
    pub(super) split: usize,
    /// Localized key labels and descriptions in filtered catalog order.
    pub(super) rows: Vec<(String, String)>,
    /// Selected index in the filtered rows, or zero when there are no matches.
    pub(in crate::grid) selected: usize,
    /// Vertical motion in list rows.
    pub(in crate::grid) scroll: GridView,
    /// Committed filter text shared by both scopes.
    pub(super) query: String,
    filtering: bool,
    /// Decimal prefix for the next row movement.
    pub(super) count: usize,
}

impl HelpList {
    /// Build the unfiltered window catalog for the editor or, with `manager`, Explorer.
    pub(super) fn new(manager: bool, manager_available: bool) -> Self {
        if manager {
            Self::for_window(
                catalog::explorer(),
                "help.explorer_title",
                manager_available,
            )
        } else {
            Self::build(
                catalog::editor_commands(),
                "help.editor_title",
                manager_available,
                true,
            )
        }
    }

    /// Build an unfiltered session from `bindings` and the window's `title` key.
    pub(super) fn for_window(
        bindings: Vec<(String, String)>,
        title: &'static str,
        manager_available: bool,
    ) -> Self {
        Self::build(bindings, title, manager_available, false)
    }

    fn build(
        bindings: Vec<(String, String)>,
        title: &'static str,
        manager_available: bool,
        editor: bool,
    ) -> Self {
        let mut list = Self {
            defaults: None,
            catalogs: [
                if editor {
                    super::catalog::vim()
                } else {
                    Vec::new()
                },
                bindings,
                super::catalog::global(manager_available),
            ],
            title,
            scope: if editor { Scope::Vim } else { Scope::Window },
            lines: Vec::new(),
            starts: Vec::new(),
            width: None,
            split: 0,
            rows: Vec::new(),
            selected: 0,
            scroll: GridView::default(),
            query: String::new(),
            filtering: false,
            count: 0,
        };
        list.refilter(0.);
        list
    }

    pub(in crate::grid) fn has_vim(&self) -> bool {
        !self.catalogs[Scope::Vim as usize].is_empty()
    }

    pub(super) fn adjacent(&self, right: bool) -> Scope {
        match (self.scope, right) {
            (Scope::Vim, true) | (Scope::Global, false) => Scope::Window,
            (Scope::Window, false) if self.has_vim() => Scope::Vim,
            (Scope::Window, true) => Scope::Global,
            _ => self.scope,
        }
    }

    pub(super) fn replace_commands(
        &mut self,
        vim_enabled: bool,
        replaced: &std::collections::HashSet<nanobug::shortcuts::bindings::Sequence>,
        vim: Vec<(String, String)>,
        window: Vec<(String, String)>,
        global: Vec<(String, String)>,
    ) {
        let previous_scope = self.scope;
        let defaults = self.defaults.get_or_insert_with(|| self.catalogs.clone());
        self.catalogs.clone_from(defaults);
        let editor = self.has_vim();
        if editor && vim_enabled {
            // Workspace supplies live word-motion and inner-word examples.
            // The initial groups follow the declaration order in the catalog.
            let mut groups = nanobug::shortcuts::vim::TABLES
                .iter()
                .flat_map(|table| table.iter());
            self.catalogs[Scope::Vim as usize].retain(|_| {
                !groups.next().is_some_and(|group| {
                    matches!(
                        group.description,
                        "shortcut_guide.words" | "shortcut_guide.inside"
                    )
                })
            });
        }
        let compact = replaced
            .iter()
            .filter_map(catalog::compact_key)
            .collect::<std::collections::HashSet<_>>();
        for (index, catalog) in self.catalogs.iter_mut().enumerate() {
            catalog.retain_mut(|(keys, _)| {
                let remaining = keys
                    .split(" / ")
                    .filter(|key| {
                        if index == Scope::Vim as usize && compact.contains(*key) {
                            return false;
                        }
                        let label = match *key {
                            "←" => "Left",
                            "→" => "Right",
                            "↑" => "Up",
                            "↓" => "Down",
                            "Esc" => "Escape",
                            key => key,
                        };
                        !label
                            .parse::<nanobug::shortcuts::bindings::Sequence>()
                            .is_ok_and(|key| replaced.contains(&key))
                    })
                    .collect::<Vec<_>>()
                    .join(" / ");
                *keys = remaining;
                !keys.is_empty()
            });
        }
        if editor && vim_enabled {
            self.catalogs[Scope::Vim as usize].extend(vim);
        } else {
            self.catalogs[Scope::Vim as usize].clear();
            if self.scope == Scope::Vim {
                self.scope = Scope::Window;
            }
        }
        self.catalogs[Scope::Window as usize].extend(window);
        self.catalogs[Scope::Global as usize].extend(global);
        self.update_matches(0., self.scope == previous_scope);
    }

    /// Border title for the pane that opened help.
    pub(super) fn window_title(&self) -> &'static str {
        i18n::text(self.title)
    }

    /// Catalog currently selected in the title and displayed in the list.
    pub(super) fn scope(&self) -> Scope {
        self.scope
    }

    /// Rebuild visual lines only after a resize or a catalog change.
    pub(in crate::grid) fn reflow(&mut self, width: usize, spacing: &crate::ui::text::TextSpacing) {
        if self.width == Some(width) {
            return;
        }
        self.width = Some(width);
        self.split = self
            .rows
            .iter()
            .map(|(k, _)| spacing.columns(k) + 3)
            .max()
            .unwrap_or(3)
            .min((width / 3).max(3));
        self.lines.clear();
        self.starts.clear();
        for (key, detail) in &self.rows {
            // Center each rule in its own row, outside both adjacent selections.
            if !self.starts.is_empty() {
                self.lines.push((0..0, 0..0));
            }
            self.starts.push(self.lines.len());
            let mut keys = wrap(key, self.split.saturating_sub(2), spacing);
            let mut details = wrap(detail, width.saturating_sub(self.split + 1), spacing);
            loop {
                match (keys.next(), details.next()) {
                    (None, None) => break,
                    (k, d) => self
                        .lines
                        .push((k.unwrap_or_default(), d.unwrap_or_default())),
                }
            }
        }
    }

    pub(in crate::grid) fn line_count(&self) -> usize {
        if self.width.is_some() {
            self.lines.len()
        } else {
            self.len()
        }
    }

    pub(super) fn entry_at(&self, line: usize) -> usize {
        if self.width.is_none() {
            return line;
        }
        self.starts
            .partition_point(|&start| start <= line)
            .saturating_sub(1)
    }

    pub(in crate::grid) fn selected_line(&self) -> usize {
        self.starts
            .get(self.selected)
            .copied()
            .unwrap_or(self.selected)
    }

    /// Visual rows covered by the selected binding, including wrapped text.
    pub(in crate::grid) fn selected_lines(&self) -> std::ops::Range<usize> {
        let start = self.selected_line();
        let end = self
            .starts
            .get(self.selected + 1)
            .map(|&next| next - 1)
            .unwrap_or_else(|| self.line_count());
        start..end
    }

    /// Separator rows do not accept pointer selection.
    pub(super) fn binding_at(&self, line: usize) -> Option<usize> {
        let (key, detail) = self.lines.get(line)?;
        (!key.is_empty() || !detail.is_empty()).then(|| self.entry_at(line))
    }

    /// Fractional offsets of visible boundaries between bindings.
    pub(super) fn separators(&self, height: usize) -> impl Iterator<Item = f32> + '_ {
        let top = self.scroll.y().position();
        self.starts
            .iter()
            .skip(1)
            .map(move |&line| line as f32 - 0.5 - top)
            .skip_while(|&offset| offset <= 0.)
            .take_while(move |&offset| offset < height as f32)
    }

    /// Number of rows in the filtered list.
    pub(in crate::grid) fn len(&self) -> usize {
        self.rows.len()
    }

    /// Select an open `scope`, preserving the filter and rebuilding rows at `now` if it changed.
    pub(in crate::grid) fn select_scope(&mut self, scope: Scope, now: f64) -> bool {
        self.cancel_navigation();
        if self.scope == scope || (scope == Scope::Vim && !self.has_vim()) {
            return false;
        }
        self.scope = scope;
        self.refilter(now);
        true
    }

    /// Move the caret by signed `rows`, returning the reveal intent.
    pub(super) fn move_selection(&mut self, rows: isize) -> ScrollInput {
        self.select_row(self.selected.saturating_add_signed(rows))
    }

    /// Select zero-based `row`, clamped to the filtered list, and request a reveal.
    pub(super) fn select_row(&mut self, row: usize) -> ScrollInput {
        self.selected = row.min(self.len().saturating_sub(1));
        ScrollInput::Reveal
    }

    /// Visit the next match, or the previous match when `backward` is true, wrapping at the ends.
    pub(super) fn repeat_search(&mut self, backward: bool) -> ScrollInput {
        if self.query.trim().is_empty() || self.len() == 0 {
            return ScrollInput::Advance;
        }
        let row = if backward {
            self.selected.checked_sub(1).unwrap_or(self.len() - 1)
        } else {
            (self.selected + 1) % self.len()
        };
        self.select_row(row)
    }

    /// Discard a partial Normal motion when a different input takes over.
    pub(in crate::grid) fn cancel_navigation(&mut self) {
        self.count = 0;
    }

    /// Apply `input` over `height` visible rows at time `now`.
    /// Return whether retained cells changed and the animated displacement in rows.
    pub(in crate::grid) fn track(
        &mut self,
        input: ScrollInput,
        height: usize,
        now: f64,
    ) -> (bool, f32) {
        let before = (self.selected, self.scroll.y().first_cell());
        // Pinning the caret to a whole visible row during a click would snap a
        // partially clipped selection. Let the requested position settle first.
        let positioning = matches!(input, ScrollInput::Position(_))
            || matches!(input, ScrollInput::Advance)
                && self.scroll.is_active()
                && !self.scroll.y().wheel_active();
        let caret = (!self.is_filtering() && !positioning).then_some(self.selected_line());
        let total = self.line_count();
        let (caret, delta) = self
            .scroll
            .y_mut()
            .track_rows(input, caret, height, total, now);
        if let Some(line) = caret {
            let entry = self.entry_at(line);
            self.selected = if self
                .starts
                .get(entry)
                .is_some_and(|&start| start < self.scroll.y().first_cell())
            {
                (entry + 1).min(self.len().saturating_sub(1))
            } else {
                entry
            };
        }
        (
            before != (self.selected, self.scroll.y().first_cell()),
            delta,
        )
    }

    /// Whether native text belongs to the filter prompt.
    pub(in crate::grid) fn is_filtering(&self) -> bool {
        self.filtering
    }

    pub(super) fn start_filter(&mut self) {
        self.filtering = true;
    }

    pub(in crate::grid) fn finish_filter(&mut self, cancel: bool, now: f64) {
        self.filtering = false;
        if cancel && !self.query.is_empty() {
            self.query.clear();
            self.refilter(now);
        }
    }

    /// Append committed native `text` to the single-line filter at animation time `now`.
    pub(in crate::grid) fn commit_filter(&mut self, text: &str, now: f64) {
        let end = self.query.len();
        self.query
            .extend(text.chars().filter(|ch| !ch.is_control()));
        if self.query.len() != end {
            self.refilter(now);
        }
    }

    /// Remove the last grapheme and refresh matches at animation time `now`.
    pub(super) fn filter_backspace(&mut self, now: f64) {
        if let Some((byte, _)) = self.query.grapheme_indices(true).next_back() {
            self.query.truncate(byte);
            self.refilter(now);
        }
    }

    /// Rebuild matches against localized descriptions and reset list position at `now`.
    fn refilter(&mut self, now: f64) {
        self.update_matches(now, false);
    }

    fn update_matches(&mut self, now: f64, preserve_if_unchanged: bool) {
        let source = &self.catalogs[self.scope as usize];
        let query = self.query.trim().to_lowercase();
        let matches = source.iter().filter(|(_, description)| {
            query.is_empty() || description.to_lowercase().contains(&query)
        });
        // Publishing bindings can leave the active page unchanged, even mid-scroll.
        if preserve_if_unchanged && matches.clone().eq(&self.rows) {
            return;
        }
        self.width = None;
        self.lines.clear();
        self.starts.clear();
        self.rows.clear();
        self.rows.extend(matches.cloned());
        self.selected = 0;
        self.scroll.y_mut().snap(0, now);
    }
}

/// Break at measured grapheme boundaries, preferring nearby word spaces.
fn wrap(
    mut text: &str,
    columns: usize,
    spacing: &crate::ui::text::TextSpacing,
) -> impl Iterator<Item = Range<usize>> {
    use crate::ui::text::UNITS_PER_COLUMN;
    let total = text.len();
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let mut end = spacing
            .fitting_cells(text, columns * UNITS_PER_COLUMN)
            .last()
            .map_or_else(
                || text.graphemes(true).next().unwrap().len(),
                |cell| cell.byte + cell.text.len(),
            );
        if end < text.len()
            && !text[end..].starts_with(' ')
            && let Some(space) = text[..end].rfind(' ').filter(|&i| i > end / 2)
        {
            end = space;
        }
        let start = total - text.len();
        let (line, rest) = text.split_at(end);
        text = rest.trim_start();
        Some(start..start + line.trim_end().len())
    })
}
