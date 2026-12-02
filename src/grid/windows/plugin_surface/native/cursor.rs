//! Logical caret and retained viewport ownership for the shared workspace cursor.

use super::*;
use crate::ui::theme::ThemeComponent;

/// The focused native component's retained text, clip and scroll transform.
pub(in crate::grid) struct NativeCursorViewport<'a> {
    /// Layer whose glyphs and effects belong to this cursor.
    pub(in crate::grid) panel: &'a Entity<RenderPanel>,
    /// Unscrolled viewport in workspace grid cells.
    pub(in crate::grid) area: Rect,
    /// Vertical animation, absent for fixed title rows.
    pub(in crate::grid) scroll: Option<&'a GridScroll>,
    /// Independent horizontal animation of text editors.
    pub(in crate::grid) columns: Option<&'a GridScroll>,
    /// Total display rows, including comparison alignment placeholders.
    pub(in crate::grid) rows: usize,
    /// Current horizontal glyph displacement in grid columns.
    pub(in crate::grid) text_displacement: f32,
    /// Navigation rows use the same half-cell caret as Explorer.
    pub(in crate::grid) row_cursor: bool,
    /// Existing theme component supplying cursor and covered-glyph colours.
    pub(in crate::grid) theme_component: Option<ThemeComponent>,
}

impl NativePanel {
    /// Resolve the logical caret in grid cells using `spacing` for editor text measurement.
    pub(in crate::grid) fn caret(
        &self,
        spacing: &TextSpacing,
    ) -> Option<(f32, f32, f32, bool, bool)> {
        if self.frame.closed {
            return None;
        }
        if self.menu_open() {
            let menu = self.frame.menu.as_ref()?;
            return (self.menu_selected < menu.items.len()).then(|| {
                row_caret(
                    self.menu_body_area(),
                    self.menu_selected,
                    self.menu_scroll.position(),
                )
            });
        }
        let area = self.pane_area(&self.focus)?;
        if let Some(title) = self.collapsed_title_area() {
            let column = if area.h == 1 {
                0
            } else {
                area.border_title_columns(None).start
            };
            return Some((
                (title.x + column) as f32,
                title.y as f32,
                1.,
                false,
                column < title.w,
            ));
        }
        if let Some(editor) = self.editor() {
            return Some(editor.body_caret(area, spacing));
        }
        let Content::List { rows, .. } = &self
            .frame
            .panes
            .iter()
            .find(|pane| pane.id == self.focus)?
            .content
        else {
            return None;
        };
        let state = self.panes.get(&self.focus)?;
        let selected = rows
            .iter()
            .position(|row| state.selected.as_ref() == Some(&row.id))?;
        Some(row_caret(
            self.body_area(&self.focus)?,
            selected,
            state.scroll.position(),
        ))
    }

    /// Provide the same retained layer and clipping geometry used to paint the focused component.
    pub(in crate::grid) fn cursor_viewport(&self) -> Option<NativeCursorViewport<'_>> {
        if self.frame.closed {
            return None;
        }
        if self.menu_open() {
            return Some(NativeCursorViewport {
                panel: self.menu_text_panel.as_ref()?,
                area: self.menu_body_area(),
                scroll: Some(&self.menu_scroll),
                columns: None,
                rows: self.frame.menu.as_ref()?.items.len(),
                text_displacement: 0.,
                row_cursor: true,
                theme_component: None,
            });
        }
        let pane = self.frame.panes.iter().find(|pane| pane.id == self.focus)?;
        let state = self.panes.get(&self.focus)?;
        let layers = state.layers.as_ref()?;
        if let Some(area) = self.collapsed_title_area() {
            return Some(NativeCursorViewport {
                panel: &layers.chrome,
                area,
                scroll: None,
                columns: None,
                rows: 1,
                text_displacement: 0.,
                row_cursor: true,
                theme_component: None,
            });
        }
        match &pane.content {
            Content::Text { document } => {
                let editor = state.editor.as_ref()?;
                let buffer = editor.buffer();
                Some(NativeCursorViewport {
                    panel: &layers.text,
                    area: editor.text_area(self.pane_area(&self.focus)?),
                    scroll: Some(&buffer.scroll),
                    columns: Some(&buffer.columns),
                    rows: if document.presentation.rows.is_empty() {
                        editor.vim().doc.display_rows()
                    } else {
                        document.presentation.rows.len()
                    },
                    text_displacement: buffer.text_displacement(),
                    row_cursor: false,
                    theme_component: Some(ThemeComponent::Editor),
                })
            }
            Content::List { rows, .. } => Some(NativeCursorViewport {
                panel: &layers.text,
                area: self.body_area(&self.focus)?,
                scroll: Some(&state.scroll),
                columns: None,
                rows: rows.len(),
                text_displacement: 0.,
                row_cursor: true,
                theme_component: state
                    .file_tree
                    .as_ref()
                    .map(|_| ThemeComponent::ExplorerTree),
            }),
            Content::Label { .. } | Content::Buttons { .. } => None,
        }
    }

    /// A collapsed ordinary pane exposes only its title; inline summary rows keep their body.
    fn collapsed_title_area(&self) -> Option<Rect> {
        let pane = self.frame.panes.iter().find(|pane| pane.id == self.focus)?;
        let area = self.pane_area(&self.focus)?;
        (!self.inline.contains(&self.focus)
            && area.w > 0
            && area.h > 0
            && area.h <= 2
            && !pane.title.is_empty()
            && matches!(pane.content, Content::List { .. } | Content::Text { .. }))
        .then_some(Rect { h: 1, ..area })
    }
}

/// Keep navigation carets in the leading column and hide partially clipped selected rows.
fn row_caret(body: Rect, selected: usize, scroll: f32) -> (f32, f32, f32, bool, bool) {
    let row = selected as f32 - scroll;
    (
        body.x as f32,
        body.y as f32 + row,
        1.,
        false,
        body.w > 0 && body.h > 0 && row >= -0.001 && row + 1. <= body.h as f32 + 0.001,
    )
}
