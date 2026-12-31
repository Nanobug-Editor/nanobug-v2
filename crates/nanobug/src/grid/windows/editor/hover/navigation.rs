//! A read-only caret over shaped documentation. Byte offsets survive reflow.
use super::*;
use crate::ui::{
    components::grid_text_field::{FieldEdit, FieldLayout, GridTextField},
    ime::Composition,
};
use std::{cell::RefCell, rc::Rc, sync::Weak};

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::grid) enum HoverMotion {
    Left,
    Right,
    Up,
    Down,
    First,
    Last,
    Search,
    CancelSearch,
    SubmitSearch,
    Next,
    Previous,
}

#[derive(Default)]
pub(in crate::grid) struct HoverNavigation {
    cursor: usize,
    preferred_x: Option<Pixels>,
    query: String,
    pub(super) search: Option<Search>,
    cache: RefCell<Option<(Weak<PreviewLayout>, Rc<ReadingText>)>>,
}

#[derive(Default)]
pub(super) struct Search {
    draft: String,
    field: GridTextField,
    composition: Composition,
}

impl Search {
    pub(super) fn layout<'a>(&'a self, columns: usize, spacing: &TextSpacing) -> FieldLayout<'a> {
        self.field
            .layout(&self.draft, &self.composition, columns - 3, spacing)
    }
}

struct ReadingText {
    text: String,
    cells: Vec<(usize, Bounds<Pixels>)>,
}

impl ReadingText {
    fn index(&self, cursor: usize) -> usize {
        self.cells
            .partition_point(|(i, _)| *i < cursor)
            .min(self.cells.len().saturating_sub(1))
    }

    fn find(&self, query: &str, cursor: usize, backwards: bool) -> Option<usize> {
        if query.is_empty() {
            return None;
        }
        if backwards {
            self.text
                .rmatch_indices(query)
                .map(|(i, _)| i)
                .find(|&i| i < cursor)
                .or_else(|| self.text.rfind(query))
        } else {
            self.text
                .match_indices(query)
                .map(|(i, _)| i)
                .find(|&i| i > cursor)
                .or_else(|| self.text.find(query))
        }
    }

    fn vertical(&self, i: usize, x: Pixels, down: bool) -> usize {
        let y = self.cells[i].1.top();
        // Wrapped cells in adjacent table columns may overlap vertically in text order.
        self.cells
            .iter()
            .enumerate()
            .filter(|(_, (_, b))| if down { b.top() > y } else { b.top() < y })
            .min_by_key(|(_, (_, b))| ((b.top() - y).abs(), (b.left() - x).abs()))
            .map(|(j, _)| j)
            .unwrap_or(i)
    }
}

impl HoverNavigation {
    fn reading(&self, popup: &DefinitionHoverPopup) -> Rc<ReadingText> {
        let mut cache = self.cache.borrow_mut();
        if let Some((layout, text)) = cache.as_ref()
            && layout.as_ptr() == Arc::as_ptr(&popup.layout)
        {
            return text.clone();
        }
        let (text, cells) = popup.layout.navigation_text();
        let reading = Rc::new(ReadingText { text, cells });
        *cache = Some((Arc::downgrade(&popup.layout), reading.clone()));
        reading
    }

    pub(in crate::grid) fn composition(&self) -> Option<&Composition> {
        Some(&self.search.as_ref()?.composition)
    }

    pub(in crate::grid) fn composition_mut(&mut self) -> Option<&mut Composition> {
        Some(&mut self.search.as_mut()?.composition)
    }

    pub(in crate::grid) fn insert(&mut self, text: &str) {
        if let Some(search) = &mut self.search
            && let Some(line) = text.lines().next().filter(|line| !line.is_empty())
        {
            search.field.insert(&mut search.draft, line);
        }
    }

    pub(in crate::grid) fn edit(&mut self, action: FieldEdit, extend: bool) {
        if let Some(search) = &mut self.search {
            search.field.apply(&mut search.draft, action, extend);
        }
    }

    pub(in crate::grid) fn link<'a>(&self, popup: &'a DefinitionHoverPopup) -> Option<&'a str> {
        let reading = self.reading(popup);
        let bounds = reading.cells.get(reading.index(self.cursor))?.1;
        popup
            .layout
            .link_at(bounds.origin + point(bounds.size.width * 0.25, bounds.size.height * 0.5))
    }

    /// Keep a visible caret after paging, wheeling or entering a scrolled popup.
    pub(in crate::grid) fn follow_view(
        &mut self,
        popup: &DefinitionHoverPopup,
        target: usize,
        lh: f32,
    ) {
        let reading = self.reading(popup);
        let top = px((target as f32).min(popup.scroll_limit) * lh);
        let bottom = top + popup.body.size.height;
        let i = reading.index(self.cursor);
        let Some((_, current)) = reading.cells.get(i) else {
            return;
        };
        if current.top() >= top && current.bottom() <= bottom {
            return;
        }
        let y = if current.top() < top { top } else { bottom };
        if let Some((byte, _)) = reading
            .cells
            .iter()
            .filter(|(_, b)| b.bottom() > top && b.top() < bottom)
            .min_by_key(|(_, b)| {
                (
                    b.top() < top || b.bottom() > bottom,
                    (b.top() - y).abs(),
                    b.left(),
                )
            })
        {
            self.cursor = *byte;
            self.preferred_x = None;
        }
    }

    /// Return the smooth scroll destination needed to reveal the moved caret.
    pub(in crate::grid) fn command(
        &mut self,
        popup: &DefinitionHoverPopup,
        motion: HoverMotion,
        lh: f32,
    ) -> Option<usize> {
        use HoverMotion::*;
        if motion == Search {
            self.search = Some(self::Search::default());
            return None;
        }
        if motion == CancelSearch {
            self.search = None;
            return None;
        }
        if motion == SubmitSearch {
            let search = self.search.take()?;
            if !search.draft.is_empty() {
                self.query = search.draft;
            }
        }
        let reading = self.reading(popup);
        let i = reading.index(self.cursor);
        let current = reading.cells.get(i)?.1;
        let next = match motion {
            Left => i.saturating_sub(1),
            Right => (i + 1).min(reading.cells.len() - 1),
            Up | Down => {
                let x = *self.preferred_x.get_or_insert(current.left());
                reading.vertical(i, x, motion == Down)
            }
            First => 0,
            Last => reading.cells.len() - 1,
            Next | Previous | SubmitSearch => {
                reading.index(reading.find(&self.query, self.cursor, motion == Previous)?)
            }
            _ => return None,
        };
        if !matches!(motion, Up | Down) {
            self.preferred_x = None;
        }
        let (byte, bounds) = reading.cells[next];
        self.cursor = byte;
        let top = (popup.target as f32).min(popup.scroll_limit);
        let start = f32::from(bounds.top()) / lh;
        let end = f32::from(bounds.bottom() - popup.body.size.height) / lh;
        Some(match motion {
            First => 0,
            Last => popup.last_first_row(),
            _ if start < top => start.floor() as usize,
            _ if end > top => (end.ceil() as usize).min(popup.last_first_row()),
            _ => popup.target,
        })
    }

    pub(in crate::grid) fn caret(
        &self,
        popup: &DefinitionHoverPopup,
        m: Metrics,
        spacing: &TextSpacing,
    ) -> Option<Bounds<Pixels>> {
        if let Some(search) = &self.search {
            let x = 2. + search.layout(popup.columns, spacing).caret_columns();
            return Some(Bounds::new(
                popup.footer_bounds(m.lh).origin + point(px(x * m.cw), px(0.)),
                size(px(2.), px(m.lh)),
            ));
        }
        let reading = self.reading(popup);
        let mut bounds = reading.cells.get(reading.index(self.cursor))?.1;
        bounds.origin += popup.body.origin - point(px(0.), popup.body_offset(m.lh));
        // Keep the whole target during a scroll. The shared cursor clips its animated head.
        Some(bounds)
    }

    pub(in crate::grid) fn cursor_text(
        &self,
        popup: &DefinitionHoverPopup,
        lh: f32,
    ) -> Option<crate::grid::render::CursorText> {
        if self.search.is_some() {
            return None;
        }
        let reading = self.reading(popup);
        let cell = reading.cells.get(reading.index(self.cursor))?.1;
        let origin = popup.body.origin - point(px(0.), popup.body_offset(lh));
        popup.layout.cursor_text(cell, origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_search_wraps_in_both_directions_using_utf8_offsets() {
        let reading = ReadingText {
            text: "中 i32\ni32".into(),
            cells: vec![],
        };
        assert_eq!(reading.find("i32", 4, false), Some(8));
        assert_eq!(reading.find("i32", 8, false), Some(4));
        assert_eq!(reading.find("i32", 4, true), Some(8));
        assert_eq!(reading.find("i32", 8, true), Some(4));
        assert_eq!(reading.find("", 0, false), None);
        assert_eq!(reading.find("I32", 0, false), None);
    }

    #[test]
    fn hover_vertical_motion_preserves_x_across_short_visual_rows() {
        let cell = |x, y| Bounds::new(point(px(x), px(y)), size(px(8.), px(16.)));
        let reading = ReadingText {
            text: "abcde".into(),
            cells: vec![
                (0, cell(0., 0.)),
                (1, cell(8., 0.)),
                (2, cell(0., 16.)),
                (3, cell(0., 32.)),
                (4, cell(8., 32.)),
            ],
        };
        assert_eq!(reading.vertical(1, px(8.), false), 1);
        assert_eq!(reading.vertical(1, px(8.), true), 2);
        assert_eq!(reading.vertical(2, px(8.), true), 4);
        assert_eq!(reading.vertical(4, px(8.), true), 4);
        assert_eq!(reading.vertical(2, px(8.), false), 1);
    }
}
