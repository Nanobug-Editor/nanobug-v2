//! The palette owns the search field, its input composition and the scrolling selection.
pub(in crate::grid) mod center;
mod view;
use crate::{
    grid::render::Rect,
    ui::{
        components::{
            grid_text_field::{FieldEdit, GridTextField},
            grid_view::GridView,
        },
        ime::Composition,
    },
};
use nanobug::{animation::scroll::ScrollInput, commands::Target};
use serde_json::Value;
pub(in crate::grid) use view::{Action, Buttons};

/// A row can request a follow-up only after the workspace accepts its selection.
pub(in crate::grid) enum Press<T> {
    Button(T),
    Row(usize, Option<T>),
}

#[derive(Clone, Copy, PartialEq)]
pub(in crate::grid) enum Kind {
    Commands,
    Capture,
    Report,
    Bindings,
    Details,
}

pub(in crate::grid) struct Row {
    pub id: String,
    pub title: String,
    pub disabled: Option<String>,
    pub args: Value,
    pub keys: Vec<String>,
    pub target: Option<Target>,
    pub registration: Option<nanobug::commands::Registration>,
}

pub(in crate::grid) struct Palette {
    center: Option<Box<center::Center>>,
    rows: Vec<Row>,
    previous: Option<Box<Self>>,
    kind: Kind,
    header: String,
    matches: Vec<usize>,
    selected: usize,
    query: String,
    field: GridTextField,
    composition: Composition,
    scroll: GridView,
    wheel: f32,
    rejected_first_click: bool,
    reveal: bool,
}

impl Palette {
    pub(in crate::grid) fn new(rows: Vec<Row>) -> Self {
        let mut palette = Self {
            center: None,
            rows,
            previous: None,
            kind: Kind::Commands,
            header: String::new(),
            matches: Vec::new(),
            selected: 0,
            query: String::new(),
            field: GridTextField::with_limit(1024),
            composition: Composition::default(),
            scroll: GridView::default(),
            wheel: 0.,
            rejected_first_click: false,
            reveal: true,
        };
        palette.filter();
        palette
    }

    pub(in crate::grid) fn inspection(kind: Kind, header: String, rows: Vec<Row>) -> Self {
        let mut view = Self::new(rows);
        view.kind = kind;
        view.header = header;
        view
    }

    pub(in crate::grid) fn details(self, title: String, rows: Vec<Row>) -> Self {
        let mut details = Self::inspection(Kind::Details, title, rows);
        details.previous = Some(Box::new(self));
        details
    }

    pub(in crate::grid) fn can_expand(&self) -> bool {
        self.kind == Kind::Details && self.selected().is_some_and(|row| row.keys.len() > 1)
    }

    pub(in crate::grid) fn back(&mut self) -> bool {
        let Some(previous) = self.previous.take() else {
            return false;
        };
        *self = *previous;
        true
    }

    pub(in crate::grid) fn kind(&self) -> Kind {
        self.kind
    }

    pub(in crate::grid) fn height(&self) -> usize {
        if let Some(center) = self.center.as_deref() {
            match center {
                center::Center::List { .. } => 25,
                _ => (self.row_count() + 8).clamp(12, 25),
            }
        } else if self.accepts_text() {
            20
        } else {
            (self.matches.len() + 6).clamp(7, 20)
        }
    }

    pub(in crate::grid) fn accepts_text(&self) -> bool {
        self.kind == Kind::Commands
            || self
                .center
                .as_deref()
                .is_some_and(center::Center::accepts_text)
    }

    /// Keep the search field intact. Report whether the selected command and
    /// its arguments still match so a details view can be restored safely.
    pub(in crate::grid) fn replace_rows(&mut self, rows: Vec<Row>) -> bool {
        let selected = self
            .selected()
            .map(|row| (row.id.clone(), row.args.clone()));
        self.rows = rows;
        self.filter();
        if let Some((id, args)) = selected
            && let Some(index) = self
                .matches
                .iter()
                .position(|&n| self.rows[n].id == id && self.rows[n].args == args)
        {
            self.selected = index;
            return true;
        }
        false
    }

    fn filter(&mut self) {
        let raw = self.query.trim();
        let query = raw.to_lowercase();
        let terms = query.split_whitespace().collect::<Vec<_>>();
        // Both "[ B" (physical strokes) and "[B" (Vim notation) identify
        // the same shortcut. Never compact the translated title or the ID.
        let exact_key = |label: &str| {
            label == raw
                || label.contains(' ') && label.chars().filter(|&c| c != ' ').eq(raw.chars())
        };
        self.matches = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                if terms.is_empty() {
                    return Some(index);
                }
                if row.keys.iter().any(|label| exact_key(label)) {
                    return Some(index);
                }
                let search =
                    format!("{} {} {}", row.title, row.id, row.keys.join(" ")).to_lowercase();
                terms
                    .iter()
                    .all(|part| search.contains(part))
                    .then_some(index)
            })
            .collect();
        self.matches.sort_by_cached_key(|&index| {
            let row = &self.rows[index];
            // Filter prose case-insensitively, then prioritize the physical key:
            // the Vim actions on x and X can be genuinely different commands.
            let rank = if raw.is_empty() || row.id.eq_ignore_ascii_case(raw) {
                0
            } else if row.keys.iter().any(|label| exact_key(label)) {
                1
            } else if row.keys.iter().any(|key| key.eq_ignore_ascii_case(raw)) {
                2
            } else if row.title.to_lowercase() == query {
                3
            } else {
                4
            };
            (rank, row.disabled.is_some())
        });
        self.selected = 0;
        self.reveal = true;
    }

    pub(in crate::grid) fn selected(&self) -> Option<&Row> {
        self.matches
            .get(self.selected)
            .map(|&index| &self.rows[index])
    }

    pub(in crate::grid) fn composition(&self) -> &Composition {
        &self.composition
    }

    pub(in crate::grid) fn composition_mut(&mut self) -> &mut Composition {
        &mut self.composition
    }

    pub(in crate::grid) fn insert(&mut self, text: &str) {
        if !self.accepts_text() {
            return;
        }
        self.composition.clear();
        if !text.chars().any(char::is_control)
            && self.field.insert(&mut self.query, text)
            && !self.editing_field()
        {
            self.filter();
        }
    }

    pub(in crate::grid) fn edit(&mut self, action: FieldEdit, extend: bool) {
        if self.accepts_text()
            && self.field.apply(&mut self.query, action, extend)
            && !self.editing_field()
        {
            self.filter();
        }
    }

    pub(in crate::grid) fn move_by(&mut self, rows: isize) {
        self.selected = self
            .selected
            .saturating_add_signed(rows)
            .min(self.row_count().saturating_sub(1));
        self.reveal = true;
    }

    pub(in crate::grid) fn can_select(&self, area: Rect, row: usize) -> bool {
        !self.recording()
            && self
                .scroll
                .rows(self.row_count(), self.body(area).h)
                .range()
                .contains(&row)
    }

    /// A center list search and its currently selected row share the same index.
    pub(in crate::grid) fn navigation_target(&self) -> (usize, bool) {
        (self.selected, self.accepts_text())
    }

    /// A new single click always starts an independent gesture.
    pub(in crate::grid) fn follows_rejected_click(&mut self, count: usize) -> bool {
        std::mem::take(&mut self.rejected_first_click) && count == 2
    }

    pub(in crate::grid) fn reject_first_click(&mut self) {
        self.rejected_first_click = true;
    }

    pub(in crate::grid) fn select_row(&mut self, row: usize) {
        self.selected = row;
        match self.center.as_deref_mut() {
            Some(center::Center::List { search, .. }) => *search = false,
            Some(center::Center::Sequences(page)) => page.leave_list_search(),
            _ => {}
        }
    }

    pub(in crate::grid) fn take_wheel_rows(&mut self, delta: f32) -> isize {
        self.wheel += delta;
        let rows = self.wheel.trunc() as isize;
        self.wheel -= rows as f32;
        rows
    }

    pub(in crate::grid) fn track(&mut self, input: ScrollInput, area: Rect, now: f64) -> bool {
        let first = self.scroll.y().first_cell();
        let previous = self.selected;
        let input = if std::mem::take(&mut self.reveal) {
            ScrollInput::Reveal
        } else {
            input
        };
        let height = self.body(area).h;
        let count = self.row_count();
        let (selected, _) = self.scroll.y_mut().track_rows(
            input,
            (count != 0).then_some(previous),
            height,
            count,
            now,
        );
        if let Some(row) = selected
            && !self.editing_field()
        {
            self.selected = row;
        }
        first != self.scroll.y().first_cell() || previous != self.selected
    }

    pub(in crate::grid) fn scrolling(&self) -> bool {
        self.scroll.is_active()
    }

    pub(in crate::grid) fn fraction(&self) -> f32 {
        self.scroll.y().fraction()
    }
}
