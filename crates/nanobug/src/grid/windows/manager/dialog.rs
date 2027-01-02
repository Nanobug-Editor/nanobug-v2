//! Bind the Explorer filter, filename editor and recycle confirmation to their input surfaces.

use crate::{
    grid::render::{Frame, Metrics, Rect},
    ui::{
        components::{
            grid_confirm::{ConfirmLayout, ConfirmRow, GridConfirm},
            grid_key_hints::GridKeyHints,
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

    /// The body and confirmation row are hidden together below this frame size.
    fn fits(area: Rect) -> bool {
        area.w >= 5 && area.h >= 5
    }

    /// Measure `buttons` inside `area` with the frame's `spacing`, above any filter hints.
    pub(in crate::grid) fn actions(
        &self,
        area: Rect,
        spacing: &TextSpacing,
        buttons: &GridConfirm<bool>,
    ) -> ConfirmLayout<bool> {
        let below = if self.filter().is_some() { 2 } else { 1 };
        buttons.layout(area, ConfirmRow::bottom(below).centered(), spacing)
    }

    /// Empty results disable acceptance but still allow cancellation until a job starts.
    fn choice_enabled(&self, accept: bool) -> bool {
        !self.busy
            && (!accept
                || self
                    .filter()
                    .is_none_or(|filter| filter.selected().is_some()))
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
        if self.busy || !Self::fits(area) || !area.contains(x, y) {
            return None;
        }
        if let Some(accept) = self
            .actions(area, spacing, buttons)
            .click((x, y), event.click_count)
        {
            return self.choice_enabled(accept).then_some(accept);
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
        navigation: Option<&[Option<String>; 2]>,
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
        if !Self::fits(area) {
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
        if let Some(keys) = navigation {
            let mut hints = GridKeyHints::new(area.w.saturating_sub(4))
                .with_unbound(i18n::text("palette.unbound"));
            hints.push_keys(
                i18n::text("palette.navigate"),
                keys.each_ref().map(Option::as_deref),
                spacing,
            );
            frame.key_hints(area.h - 2, 2, &hints, (TEXT, TEXT), spacing);
        }
        for button in self.actions(area, spacing, buttons).buttons() {
            frame.button_enabled(
                button.row,
                button,
                TEXT,
                spacing,
                self.choice_enabled(button.action),
            );
        }
        frame
    }
}
