//! Bind the Explorer filter, filename editor and recycle confirmation to their input surfaces.

use crate::{
    grid::render::{Frame, LabelStyle, Metrics, Rect},
    ui::{
        components::{
            grid_confirm::{ButtonAlign, ConfirmButton, GridConfirm},
            grid_text_field::{BorderedField, FieldContent, FieldEdit, GridTextField},
        },
        ime::Composition,
        text::TextSpacing,
        theme::{GOLD, TEXT},
    },
};
use gpui::MouseDownEvent;
use nanobug::i18n;
use std::path::PathBuf;

pub(in crate::grid) enum FileRequest {
    Filter(Box<super::filter::TreeFilter>),
    NewFile,
    NewFolder,
    Rename(PathBuf, bool),
    Trash(Vec<PathBuf>),
}

impl FileRequest {
    /// Sorted paths put each marked parent before all its descendants.
    pub(in crate::grid) fn trash(paths: Vec<PathBuf>) -> Self {
        let mut roots: Vec<PathBuf> = Vec::new();
        for path in paths {
            if !roots.last().is_some_and(|parent| path.starts_with(parent)) {
                roots.push(path);
            }
        }
        Self::Trash(roots)
    }
}

pub(in crate::grid) struct ManagerDialog {
    pub scope: u64,
    pub directory: PathBuf,
    pub request: FileRequest,
    pub busy: bool,
    pub composition: Composition,
    pub value: String,
    field: GridTextField,
}

impl ManagerDialog {
    pub(in crate::grid) fn new(scope: u64, directory: PathBuf, request: FileRequest) -> Self {
        let mut field = GridTextField::with_limit(usize::MAX);
        let mut value = String::new();
        if let FileRequest::Rename(path, folder) = &request {
            value = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let end = if *folder {
                value.len()
            } else {
                path.file_stem()
                    .map_or(value.len(), |stem| stem.to_string_lossy().len())
            };
            field.select_prefix(&value, end);
        }
        Self {
            scope,
            directory,
            request,
            busy: false,
            field,
            value,
            composition: Composition::default(),
        }
    }

    pub(in crate::grid) fn accepts_text(&self) -> bool {
        !self.busy && !matches!(self.request, FileRequest::Trash(_))
    }

    pub(in crate::grid) fn insert(&mut self, text: &str) {
        self.composition.clear();
        if self.field.insert_filtered(&mut self.value, text)
            && let FileRequest::Filter(filter) = &mut self.request
        {
            filter.update(&self.value);
        }
    }

    pub(in crate::grid) fn edit(&mut self, action: FieldEdit, extend: bool) {
        if self.field.apply(&mut self.value, action, extend)
            && let FileRequest::Filter(filter) = &mut self.request
        {
            filter.update(&self.value);
        }
    }

    fn input(&self, area: Rect) -> BorderedField {
        if let Some(filter) = self.filter() {
            return filter.input(area);
        }
        BorderedField::new(
            Rect {
                x: 2,
                y: 1,
                w: area.w.saturating_sub(4),
                h: 1,
            },
            None,
        )
    }

    pub(in crate::grid) fn caret(
        &self,
        area: Rect,
        spacing: &TextSpacing,
    ) -> (f32, f32, f32, bool, bool) {
        let input = self.input(area);
        let slot = input.text_area();
        let layout = input.layout(&self.field, &self.value, &self.composition, spacing);
        (
            (area.x + slot.x) as f32 + layout.caret_columns(),
            (area.y + slot.y) as f32,
            1.,
            self.accepts_text(),
            self.accepts_text(),
        )
    }

    fn slots(
        &self,
        area: Rect,
        spacing: &TextSpacing,
        buttons: &GridConfirm<bool>,
    ) -> Vec<ConfirmButton<bool>> {
        buttons.slots(2..area.w.saturating_sub(2), ButtonAlign::Center, 2, spacing)
    }

    fn button_row(&self, area: Rect) -> usize {
        if self.filter().is_some() {
            area.h.saturating_sub(3)
        } else {
            3
        }
    }

    pub(in crate::grid) fn press(
        &mut self,
        event: &MouseDownEvent,
        area: Rect,
        metrics: Metrics,
        spacing: &TextSpacing,
        buttons: &GridConfirm<bool>,
    ) -> Option<bool> {
        let (x, y) = metrics.cell(event.position);
        if self.busy || !area.contains(x, y) {
            return None;
        }
        if y == area.y + self.button_row(area) && event.click_count == 1 {
            return GridConfirm::hit(&self.slots(area, spacing, buttons), x - area.x).filter(
                |&accept| {
                    !accept
                        || self
                            .filter()
                            .is_none_or(|filter| filter.selected().is_some())
                },
            );
        }
        let input = self.input(area);
        if self.accepts_text() && y == area.y + input.text_area().y && self.composition.is_empty() {
            let offset = f32::from(event.position.x - area.pixels(metrics).left()) / metrics.cw;
            let layout = input.layout(&self.field, &self.value, &self.composition, spacing);
            let byte = input.byte_at(&layout, offset, spacing);
            self.field.place(&self.value, byte, event.modifiers.shift);
        }
        None
    }

    pub(in crate::grid) fn frame(
        &self,
        area: Rect,
        spacing: &TextSpacing,
        buttons: &GridConfirm<bool>,
        hint: Option<&str>,
    ) -> Frame {
        let title = match self.request {
            FileRequest::Filter(_) => "file_tree.filter",
            FileRequest::NewFile => "manager_menu.new_file",
            FileRequest::NewFolder => "manager_menu.new_folder",
            FileRequest::Rename(..) => "manager_menu.rename_title",
            FileRequest::Trash(_) => "manager_menu.trash",
        };
        let title = i18n::text(title);
        let counted;
        let title = if let Some(filter) = self.filter() {
            let full = format!("{title} · {}", filter.len());
            counted = if spacing.columns(&full) <= area.border_title_columns(None).len() {
                full
            } else {
                format!("{} · {}", i18n::text("manager.filter"), filter.len())
            };
            &counted
        } else {
            title
        };
        let mut frame = Frame::titled(area, title, spacing);
        if area.w < 5 || area.h < 5 {
            return frame;
        }
        let slot = 2..area.w - 2;
        if let FileRequest::Trash(paths) = &self.request {
            let path = paths[0].file_name().unwrap_or_default().to_string_lossy();
            let question = i18n::format(
                "picker.confirm_trash",
                &[("count", &paths.len()), ("path", &path)],
            );
            let text = spacing.ellipsize(&question, slot.len());
            frame.label(1, slot, &text, GOLD, spacing);
        } else {
            let input = self.input(area);
            let layout = input.layout(&self.field, &self.value, &self.composition, spacing);
            if self.filter().is_some() {
                frame.bordered_text_field(
                    &input,
                    FieldContent::Editing(layout),
                    i18n::text("manager.filter_placeholder"),
                    spacing,
                );
            } else {
                frame.text_field(1, slot, &layout, spacing);
            }
        }
        if let Some(hint) = hint {
            frame.styled_label(
                area.h - 2,
                2..area.w - 2,
                hint,
                TEXT,
                spacing,
                LabelStyle::Dimmed,
            );
        }
        for button in self.slots(area, spacing, buttons) {
            let enabled = !self.busy
                && (!button.action
                    || self
                        .filter()
                        .is_none_or(|filter| filter.selected().is_some()));
            frame.button_enabled(self.button_row(area), &button, TEXT, spacing, enabled);
        }
        frame
    }
}
