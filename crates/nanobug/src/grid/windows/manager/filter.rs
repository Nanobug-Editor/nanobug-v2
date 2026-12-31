//! A projection of loaded Explorer entries. Only confirmation moves the live tree.
use super::{Entry, FileRequest, ManagerDialog, ManagerWindow, publication::TreeSnapshot};
use crate::{
    grid::render::{Frame, Metrics, Rect, SEARCH_ICON},
    ui::{
        components::{grid_text_field::BorderedField, grid_view::GridView},
        text::TextSpacing,
        theme::{GOLD, MUTED, SELECTION, TEXT},
    },
};
use gpui::MouseDownEvent;
use nanobug::{animation::scroll::ScrollInput, filesystem::display_path, i18n};
use std::sync::Arc;

pub(in crate::grid) struct TreeFilter {
    snapshot: Arc<TreeSnapshot>,
    search: Vec<String>,
    matches: Vec<usize>,
    selected: usize,
    clicked: Option<usize>,
    scroll: GridView,
    reveal: bool,
}

fn search_key(text: &str) -> String {
    text.replace('\\', "/").to_lowercase()
}

impl TreeFilter {
    pub(super) fn update(&mut self, text: &str) {
        self.clicked = None;
        self.reveal = true;
        let query = search_key(text);
        self.matches.clear();
        self.matches.extend(
            self.search
                .iter()
                .enumerate()
                .skip(1)
                .filter(|(_, path)| path.contains(&query))
                .map(|(index, _)| index),
        );
        self.selected = if query.is_empty() {
            self.snapshot.selected.saturating_sub(1)
        } else {
            0
        };
    }

    pub(in crate::grid) fn selected(&self) -> Option<&Entry> {
        self.snapshot.entries.get(self.selected_index()?)
    }

    /// Index in the immutable tree snapshot, independent of the visible viewport.
    pub(in crate::grid) fn selected_index(&self) -> Option<usize> {
        self.entry_index(self.selected)
    }

    pub(in crate::grid) fn entry_index(&self, row: usize) -> Option<usize> {
        self.matches.get(row).copied()
    }

    pub(in crate::grid) fn move_by(&mut self, delta: isize) {
        self.clicked = None;
        self.reveal = true;
        self.selected = self
            .selected
            .saturating_add_signed(delta)
            .min(self.matches.len().saturating_sub(1));
    }

    pub(in crate::grid) fn len(&self) -> usize {
        self.matches.len()
    }

    pub(in crate::grid) fn select(&mut self, row: usize) {
        self.selected = row;
        self.clicked = self.selected_index();
    }

    pub(in crate::grid) fn hit(
        &self,
        event: &MouseDownEvent,
        area: Rect,
        metrics: Metrics,
    ) -> Option<usize> {
        let body = self.body(area);
        let bounds = body.pixels(metrics);
        if !bounds.contains(&event.position) {
            return None;
        }
        let y = f32::from(event.position.y - bounds.top()) / metrics.lh;
        let index = self.scroll.rows(self.matches.len(), body.h).hit(y)?;
        (event.click_count == 1
            || event.click_count == 2
                && self.selected == index
                && self.clicked == self.entry_index(index))
        .then_some(index)
    }

    /// Keep the dialog stationary as the query narrows a large snapshot.
    pub(in crate::grid) fn height(&self) -> usize {
        let rows = self.snapshot.entries.len().saturating_sub(1).clamp(2, 10);
        4 + BorderedField::ROWS + rows
    }

    pub(super) fn input(&self, area: Rect) -> BorderedField {
        let slot = Rect {
            x: 1,
            y: 1,
            w: area.w.saturating_sub(2),
            h: area.h.saturating_sub(5).max(1),
        };
        BorderedField::new(slot, Some(SEARCH_ICON))
    }

    pub(in crate::grid) fn body(&self, area: Rect) -> Rect {
        let input = self.input(area).bounds();
        Rect {
            x: area.x + input.x,
            y: area.y + input.y + input.h,
            w: input.w,
            h: area.h.saturating_sub(4 + input.h),
        }
    }

    pub(in crate::grid) fn scrolling(&self) -> bool {
        self.scroll.is_active()
    }

    pub(in crate::grid) fn fraction(&self) -> f32 {
        self.scroll.y().fraction()
    }

    pub(in crate::grid) fn track(&mut self, area: Rect, input: ScrollInput, now: f64) -> bool {
        let first = self.scroll.y().first_cell();
        let old = self.selected;
        let height = self.body(area).h;
        let input = if std::mem::take(&mut self.reveal) {
            ScrollInput::Reveal
        } else {
            input
        };
        let (selected, _) = self.scroll.y_mut().track_rows(
            input,
            (!self.matches.is_empty()).then_some(old),
            height,
            self.matches.len(),
            now,
        );
        self.selected = selected.unwrap_or(0);
        if self.selected != old || first != self.scroll.y().first_cell() {
            self.clicked = None;
            return true;
        }
        false
    }

    pub(in crate::grid) fn rows(&self, area: Rect, spacing: &TextSpacing) -> Frame {
        let body = self.body(area);
        let first = self.scroll.y().first_cell();
        let mut rows = Frame::viewport(body.w, body.h + 1, first);
        if body.w < 3 || body.h == 0 {
            return rows;
        }
        let slot = 1..body.w - 1;
        if self.matches.is_empty() {
            rows.label(0, slot, i18n::text("picker.no_matches"), MUTED, spacing);
            return rows;
        }
        let root = &self.snapshot.entries[0].path;
        for (row, &index) in self.matches.iter().skip(first).take(body.h + 1).enumerate() {
            let entry = &self.snapshot.entries[index];
            let mut label =
                display_path(entry.path.strip_prefix(root).unwrap_or(&entry.path)).into_owned();
            if entry.directory {
                label.push(std::path::MAIN_SEPARATOR);
            }
            let selected = self.selected == first + row;
            if selected {
                rows.tint(row, 0, body.w, SELECTION);
            }
            rows.label(
                row,
                slot.clone(),
                &spacing.ellipsize_start(&label, slot.len()),
                if selected { GOLD } else { TEXT },
                spacing,
            );
        }
        rows
    }
}

impl ManagerDialog {
    pub(in crate::grid) fn filter(&self) -> Option<&TreeFilter> {
        match &self.request {
            FileRequest::Filter(filter) => Some(filter),
            _ => None,
        }
    }

    pub(in crate::grid) fn filter_mut(&mut self) -> Option<&mut TreeFilter> {
        match &mut self.request {
            FileRequest::Filter(filter) => Some(filter),
            _ => None,
        }
    }
}

impl ManagerWindow {
    pub(in crate::grid) fn filter_dialog(&self, scope: u64) -> Option<ManagerDialog> {
        let snapshot = self.publication.borrow_mut().prepare(&self.tree)?;
        let search = snapshot
            .entries
            .iter()
            .map(|entry| {
                let path = entry
                    .path
                    .strip_prefix(&self.tree.root)
                    .unwrap_or(&entry.path);
                search_key(&display_path(path))
            })
            .collect();
        let mut filter = TreeFilter {
            snapshot,
            search,
            matches: Vec::new(),
            selected: 0,
            clicked: None,
            scroll: GridView::default(),
            reveal: true,
        };
        filter.update("");
        Some(ManagerDialog::new(
            scope,
            self.tree.root.clone(),
            FileRequest::Filter(Box::new(filter)),
        ))
    }

    /// A refresh may move, replace or remove a row while the dialog is open.
    pub(in crate::grid) fn locate_filtered(&mut self, entry: &Entry) -> bool {
        let Some(row) =
            self.tree.entries.iter().position(|current| {
                current.path == entry.path && current.directory == entry.directory
            })
        else {
            return false;
        };
        if !std::fs::symlink_metadata(&entry.path)
            .is_ok_and(|meta| meta.is_dir() == entry.directory)
        {
            return false;
        }
        self.select_row(row);
        true
    }
}
