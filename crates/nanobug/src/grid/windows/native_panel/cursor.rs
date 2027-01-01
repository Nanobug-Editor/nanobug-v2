//! Logical caret and retained viewport ownership for the shared workspace cursor.

use super::*;
use crate::grid::render::pane_border_offsets;
use crate::ui::theme::ThemeComponent;
use gpui::Bounds;
use nanobug::animation::scroll::GridScroll;

/// The focused native component's retained text, clip and scroll transform.
pub(in crate::grid) struct NativeCursorViewport<'a> {
    /// Layer whose glyphs and effects belong to this cursor.
    pub(in crate::grid) panel: &'a Entity<RenderPanel>,
    /// Unscrolled viewport in workspace grid cells.
    pub(in crate::grid) area: Rect,
    /// Painted clip, including fractional title movement at stacked window seams.
    pub(in crate::grid) clip: Bounds<Pixels>,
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
    /// Resolve the caret in grid cells using text `spacing` and painted border `metrics`.
    pub(in crate::grid) fn caret(
        &self,
        spacing: &TextSpacing,
        metrics: Metrics,
    ) -> Option<(f32, f32, f32, bool, bool)> {
        if self.frame.closed {
            return None;
        }
        if self.context_open() {
            let (area, selected, scroll) = self
                .context_menu
                .as_ref()?
                .row_position(self.context_viewport(), spacing)?;
            return Some(row_caret(area, selected, scroll));
        }
        if self.menu_open() {
            let menu = self.frame.menu.as_ref()?;
            return (self.menu_selected < menu.items.len()).then(|| {
                row_caret(
                    self.menu_body_area(),
                    self.menu_selected,
                    self.menu_scroll.y().position(),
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
                f32::from(self.collapsed_title_clip(metrics)?.top() - metrics.origin.y)
                    / metrics.lh,
                1.,
                false,
                column < title.w,
            ));
        }
        if let Some(editor) = self.editor() {
            return Some(editor.body_caret(self.editor_area(&self.focus)?, spacing));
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
        let rows = state.visible_rows(rows);
        let selected = state.selected_index(rows)?;
        Some(row_caret(
            self.body_area(&self.focus)?,
            selected,
            state.scroll.y().position(),
        ))
    }

    /// Provide the same retained layer and clipping geometry used to paint the focused component.
    pub(in crate::grid) fn cursor_viewport(
        &self,
        metrics: Metrics,
    ) -> Option<NativeCursorViewport<'_>> {
        if self.frame.closed {
            return None;
        }
        if self.context_open() {
            let menu = self.context_menu.as_ref()?.cursor_viewport()?;
            return Some(NativeCursorViewport {
                panel: menu.panel,
                area: menu.area,
                clip: menu.area.pixels(metrics),
                scroll: Some(menu.scroll),
                columns: None,
                rows: menu.rows,
                text_displacement: 0.,
                row_cursor: true,
                theme_component: None,
            });
        }
        if self.menu_open() {
            return Some(NativeCursorViewport {
                panel: self.menu_text_panel.as_ref()?,
                area: self.menu_body_area(),
                clip: self.menu_body_area().pixels(metrics),
                scroll: Some(self.menu_scroll.y()),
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
                clip: self.collapsed_title_clip(metrics)?,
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
                    area: editor.text_area(self.editor_area(&self.focus)?),
                    clip: editor
                        .text_area(self.editor_area(&self.focus)?)
                        .pixels(metrics),
                    scroll: Some(buffer.scroll.y()),
                    columns: Some(buffer.scroll.x()),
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
                clip: self.body_area(&self.focus)?.pixels(metrics),
                scroll: Some(state.scroll.y()),
                columns: None,
                rows: state.visible_rows(rows).len(),
                text_displacement: 0.,
                row_cursor: true,
                theme_component: state.tree.as_ref().map(|_| ThemeComponent::ExplorerTree),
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

    /// Keep the title caret and its clip on the same shifted border as the retained title glyphs.
    fn collapsed_title_clip(&self, metrics: Metrics) -> Option<Bounds<Pixels>> {
        let mut clip = self.collapsed_title_area()?.pixels(metrics);
        let area = self.pane_area(&self.focus)?;
        if area.w >= 2 && area.h >= 2 {
            clip.origin.y += pane_border_offsets(area, &self.bordered_areas(), metrics).0;
        }
        Some(clip)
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
