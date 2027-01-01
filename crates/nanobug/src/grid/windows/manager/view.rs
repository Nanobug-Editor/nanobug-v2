//! Derive the file-manager border, visible tree rows and overflowing-name preview.

use super::ManagerWindow;
use crate::{
    grid::{
        render::{Frame, LabelStyle, Rect},
        windows::WindowFrame,
    },
    ui::{
        components::{
            grid_file_row::{FileRowState, GridFileRow},
            grid_shortcut::GridShortcut,
            grid_tree::TreeViewport,
            grid_window::GridWindow,
        },
        text::TextSpacing,
        theme::{GOLD, ThemeComponent},
    },
};
use nanobug::i18n;
use std::path::Path;

/// File-manager frames and the optional cross-pane filename preview.
pub(in crate::grid) struct ManagerFrames {
    /// Fixed border and window title.
    pub chrome: Frame,
    /// Tree rows outside the sticky strip, positioned in whole-tree scroll coordinates.
    pub body: Frame,
    /// Sticky tree rows drawn in a separate fixed strip using GridTree's positions.
    pub pinned: Frame,
    /// Selected filename painted above adjacent content when it overflows.
    pub preview: Option<(Rect, Frame)>,
}

impl ManagerWindow {
    /// Use the same measured slot for painting and left-click activation.
    pub(in crate::grid) fn filter_button(
        area: Rect,
        spacing: &TextSpacing,
        key: Option<&str>,
    ) -> Option<(GridShortcut<'static>, std::ops::Range<usize>)> {
        let slot = area.border_title_columns(None);
        let start = slot.start + spacing.columns(i18n::text("manager.title")) + 1;
        let caption = i18n::text("manager.filter");
        let mut button = GridShortcut::assigned_label(caption, key);
        if start + button.columns(spacing) > slot.end {
            button = GridShortcut::assigned_label(caption, None);
        }
        let end = start + button.columns(spacing);
        (end <= slot.end).then_some((button, start..end))
    }

    /// Lay out Explorer in `area`; GridTree divides its body into fixed and scrolling rows.
    pub(in crate::grid) fn grid_window(area: Rect) -> GridWindow {
        GridWindow::new(area, 0, 0)
    }

    pub(in crate::grid) fn chrome(
        area: Rect,
        selected: bool,
        spacing: &TextSpacing,
        filter_key: Option<&str>,
    ) -> Frame {
        Frame::grid_window(
            Self::grid_window(area),
            ThemeComponent::Explorer,
            selected,
            |frame, slot, ink| {
                let title = frame.label(0, slot, i18n::text("manager.title"), ink, spacing);
                Some(
                    if let Some((button, slot)) = Self::filter_button(area, spacing, filter_key) {
                        button.draw(frame, 0, slot, ink, spacing)
                    } else {
                        title
                    },
                )
            },
        )
    }

    /// Return the tree viewport inside `area`, excluding the title and pane border.
    pub(in crate::grid) fn body(area: Rect) -> Rect {
        Self::grid_window(area).body()
    }

    /// Sample sticky and scrolling row positions inside pane `area` at the current animation time.
    pub(in crate::grid) fn viewport(&self, area: Rect) -> TreeViewport<'_> {
        self.tree
            .visible
            .viewport(self.scroll.y().position(), Self::body(area).h)
    }

    /// Return the fixed strip and scrolling clip inside pane `area`, in grid cells.
    pub(in crate::grid) fn content_areas(&self, area: Rect) -> [Rect; 2] {
        let body = Self::body(area);
        let pinned = self.viewport(area).pinned_count();
        [
            Rect { h: pinned, ..body },
            Rect {
                y: body.y + pinned,
                h: body.h.saturating_sub(pinned),
                ..body
            },
        ]
    }

    /// Build the pane in `context`, highlighting `active_file` and expanding selected names within `cols`.
    pub(in crate::grid) fn frames(
        &self,
        context: WindowFrame<'_>,
        cols: usize,
        active_file: Option<&Path>,
        filter_key: Option<&str>,
        status: impl Fn(&Path) -> Option<nanobug_plugin_sdk::panel::FileStatus>,
    ) -> ManagerFrames {
        let project_name = crate::ui::components::grid_file_row::file_name(&self.tree.root);
        let modal_open = context.modal_open;
        let window = Self::grid_window(context.area);
        let tree_rect = window.body();
        let tree = Self::chrome(context.area, context.selected, context.spacing, filter_key);
        let first = self.scroll.y().first_cell();
        let mut tree_body = Frame::viewport(tree_rect.w, tree_rect.h + 1, first);
        tree_body.set_theme_component(ThemeComponent::ExplorerTree);
        let Some(snapshot) = self.publication.borrow_mut().prepare(&self.tree) else {
            return ManagerFrames {
                chrome: tree,
                body: tree_body,
                pinned: Frame::new(tree_rect.w, 0),
                preview: None,
            };
        };
        let viewport = snapshot
            .geometry
            .viewport(self.scroll.y().position(), tree_rect.h);
        let mut pinned = Frame::new(tree_rect.w, viewport.pinned_count());
        pinned.set_theme_component(ThemeComponent::ExplorerTree);
        let mut tree_name_preview = None;
        let tree_focused = context.selected;
        let rows = viewport
            .pinned_rows()
            .map(|(y, row)| (true, y, row))
            .chain(viewport.scrolling_rows().map(|(y, row)| (false, y, row)));
        for (fixed, y, row) in rows {
            let tree_body = if fixed { &mut pinned } else { &mut tree_body };
            let slot = row.content_columns(tree_rect.w.saturating_sub(1), 6);
            tree_body.tree_row(y, &row, slot, |tree_body, slot| {
                let entry = &snapshot.entries[row.id()];
                let selected = row.id() == snapshot.selected;
                if entry.path == self.tree.root {
                    if selected && let Some(tint) = FileRowState::selection(!modal_open).tint() {
                        tree_body.tint(y, 0, tree_rect.w, tint);
                    }
                    tree_body.label(y, slot, &project_name, GOLD, context.spacing);
                    return;
                }
                let x = (slot.start + 2).min(slot.end);
                let mut file = GridFileRow::new(
                    &entry.path,
                    entry.directory,
                    snapshot.expanded.contains(&entry.path),
                    0..tree_rect.w,
                );
                file.name_columns = x..slot.end;
                if !entry.directory {
                    file.status = status(&entry.path);
                }
                file.state = if selected {
                    FileRowState::selection(!modal_open)
                } else if !modal_open
                    && !entry.directory
                    && active_file == Some(entry.path.as_path())
                {
                    FileRowState::ActiveFile
                } else {
                    FileRowState::Normal
                };
                file.mark = snapshot.marked.contains(&entry.path).then_some(0);
                let left = tree_rect.x + x;
                let available = cols.saturating_sub(left + 1);
                let overflow = (selected && tree_focused && !fixed).then_some(available);
                if let Some(expanded) = tree_body.file_row(y, &file, context.spacing, overflow) {
                    let width = (context.spacing.columns(&expanded) + 1).min(available);
                    let mut frame = Frame::new(width, 1);
                    frame.set_theme_component(ThemeComponent::ExplorerTree);
                    // The tree row supplies the background under the beginning of the label.
                    let extension_start = tree_rect.w - x;
                    frame.exclude_theme_background(Rect {
                        w: extension_start,
                        h: 1,
                        ..Rect::default()
                    });
                    if let Some(tint) = file.state.tint() {
                        frame.tint(0, extension_start, width, tint);
                    }
                    let (ink, dim) = file.ink();
                    frame.styled_label(
                        0,
                        0..width,
                        &expanded,
                        ink,
                        context.spacing,
                        if dim {
                            LabelStyle::Dimmed
                        } else {
                            LabelStyle::Text
                        },
                    );
                    tree_name_preview = Some((
                        Rect {
                            x: left,
                            y: tree_rect.y + y,
                            w: width,
                            h: 1,
                        },
                        frame,
                    ));
                }
            });
        }
        ManagerFrames {
            chrome: tree,
            body: tree_body,
            pinned,
            preview: tree_name_preview,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::text::TextSpacing;
    use gpui::{FontId, NoopTextSystem};
    use std::sync::Arc;

    /// The extension uses the same selection role as the row and leaves existing row tint alone.
    #[test]
    fn overflowing_name_uses_the_same_tint_as_the_selected_tree_row() -> anyhow::Result<()> {
        let project = tempfile::tempdir()?;
        std::fs::write(project.path().join("Markdown-Preview-Notices.txt"), "")?;
        let mut manager = ManagerWindow::new(project.path().into());
        assert!(manager.select_path(&project.path().join("Markdown-Preview-Notices.txt")));
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let context = WindowFrame {
            area: Rect {
                x: 3,
                y: 1,
                w: 18,
                h: 8,
            },
            selected: true,
            modal_open: false,
            controls_hovered: false,
            spacing: &spacing,
        };
        let frames = manager.frames(context, 80, None, None, |_| {
            Some(nanobug_plugin_sdk::panel::FileStatus::Modified)
        });
        let (area, preview) = frames
            .preview
            .expect("long name should extend over the pane");
        assert_eq!(
            preview.label_ink("Markdown-Preview-Notices.txt"),
            Some((crate::ui::theme::DIFF_MODIFIED, false))
        );
        let tree = ManagerWindow::body(context.area);
        let edge = tree.x + tree.w - area.x;
        assert!(area.w > edge && edge > 0);
        assert_eq!(preview.cell_paint_at(0, edge - 1).background, 0);
        assert_eq!(
            preview.cell_paint_at(0, edge).background,
            frames
                .body
                .cell_paint_at(area.y - tree.y, tree.w - 1)
                .background,
        );
        Ok(())
    }
}
