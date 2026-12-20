//! A short filename editor or recycle confirmation over the existing Explorer panes.

use super::super::file_picker::delete_buttons;
use crate::{
    grid::render::{Frame, Metrics, Rect},
    ui::{
        components::{
            grid_confirm::{ButtonAlign, ConfirmButton, GridConfirm},
            grid_text_field::{FieldLayout, GridTextField},
        },
        ime::Composition,
        text::TextSpacing,
        theme::{GOLD, TEXT},
    },
};
use gpui::{Keystroke, MouseDownEvent};
use nanobug::i18n;
use std::path::PathBuf;

pub(in crate::grid) enum FileRequest {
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
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        self.field.insert(&mut self.value, &clean);
    }

    pub(in crate::grid) fn edit(&mut self, key: &Keystroke) -> bool {
        self.field.edit(&mut self.value, key).is_some()
    }

    fn layout<'a>(&'a self, area: Rect, spacing: &TextSpacing) -> FieldLayout<'a> {
        self.field.layout(
            &self.value,
            &self.composition,
            area.w.saturating_sub(4),
            spacing,
        )
    }

    pub(in crate::grid) fn caret(
        &self,
        area: Rect,
        spacing: &TextSpacing,
    ) -> (f32, f32, f32, bool, bool) {
        let x = (area.x + 2) as f32 + self.layout(area, spacing).caret_columns();
        (
            x,
            (area.y + 1) as f32,
            1.,
            self.accepts_text(),
            self.accepts_text(),
        )
    }

    pub(in crate::grid) fn buttons(&self) -> GridConfirm<bool> {
        if matches!(self.request, FileRequest::Trash(_)) {
            GridConfirm::new(delete_buttons())
        } else {
            GridConfirm::enter_escape()
        }
    }

    fn slots(&self, area: Rect, spacing: &TextSpacing) -> Vec<ConfirmButton<bool>> {
        self.buttons()
            .slots(2..area.w.saturating_sub(2), ButtonAlign::Center, 2, spacing)
    }

    pub(in crate::grid) fn press(
        &mut self,
        event: &MouseDownEvent,
        area: Rect,
        metrics: Metrics,
        spacing: &TextSpacing,
    ) -> Option<bool> {
        let (x, y) = metrics.cell(event.position);
        if self.busy || !area.contains(x, y) {
            return None;
        }
        if y == area.y + 3 && event.click_count == 1 {
            return GridConfirm::hit(&self.slots(area, spacing), x - area.x);
        }
        if self.accepts_text() && y == area.y + 1 && self.composition.is_empty() {
            let offset =
                f32::from(event.position.x - area.pixels(metrics).left()) / metrics.cw - 2.;
            let byte = self.layout(area, spacing).byte_at(offset.max(0.), spacing);
            self.field.place(&self.value, byte, event.modifiers.shift);
        }
        None
    }

    pub(in crate::grid) fn frame(&self, area: Rect, spacing: &TextSpacing) -> Frame {
        let title = match self.request {
            FileRequest::NewFile => "manager_menu.new_file",
            FileRequest::NewFolder => "manager_menu.new_folder",
            FileRequest::Rename(..) => "manager_menu.rename_title",
            FileRequest::Trash(_) => "manager_menu.trash",
        };
        let mut frame = Frame::titled(area, i18n::text(title), spacing);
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
            frame.text_field(1, slot, &self.layout(area, spacing), spacing);
        }
        for button in self.slots(area, spacing) {
            frame.button_enabled(3, &button, TEXT, spacing, !self.busy);
        }
        frame
    }
}
