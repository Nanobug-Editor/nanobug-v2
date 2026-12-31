//! Modal keyboard and pointer routing for the help popup.

use super::{
    HelpWindow,
    list::{HelpList, Scope},
};
use crate::grid::render::{Metrics, Rect};
use gpui::{Pixels, Point};
use nanobug::animation::scroll::ScrollInput;

/// Effect of a help action on the workspace and its native input handler.
pub(in crate::grid) enum HelpCommand {
    /// Close the popup and return input to its originating pane.
    Close,
    /// Repaint help after applying the given scroll intent.
    Update(ScrollInput),
    /// Commit clipboard text to the filter.
    Paste,
    /// Leave the filter prompt, clearing the query if `cancel` is true.
    FinishFilter { cancel: bool },
    /// Consume a key without changing the view.
    Ignore,
}

impl HelpWindow {
    pub(in crate::grid) fn operate(
        &mut self,
        action: HelpAction,
        height: usize,
        now: f64,
    ) -> HelpCommand {
        let Some(list) = &mut self.list else {
            return HelpCommand::Ignore;
        };
        list.operate(action, height, now)
    }

    /// End search at animation time `now`; clear the query when `cancel` is true.
    /// Return whether a prompt was open and needs repainting.
    pub(in crate::grid) fn finish_filter(&mut self, cancel: bool, now: f64) -> bool {
        let Some(list) = self.list.as_mut().filter(|list| list.is_filtering()) else {
            return false;
        };
        let preedit = self.composition.take();
        if !cancel {
            list.commit_filter(&preedit, now);
        }
        list.finish_filter(cancel, now);
        true
    }

    /// A hit retains the row under the pointer even during smooth scrolling.
    pub(in crate::grid) fn hit(
        &self,
        position: Point<Pixels>,
        area: Rect,
        metrics: Metrics,
    ) -> Option<(usize, usize)> {
        let body = self.body(area);
        let metrics = Self::content_metrics(metrics);
        let (x, y) = metrics.cell(position);
        if !body.contains(x, y) || !self.composition.is_empty() {
            return None;
        }
        let list = self.list.as_ref()?;
        let local = f32::from(position.y - metrics.origin.y) / metrics.lh - body.y as f32;
        let row = (local + list.scroll.y().position()).floor() as usize;
        Some((list.binding_at(row)?, list.scroll.y().first_cell()))
    }

    pub(in crate::grid) fn select(
        &mut self,
        row: usize,
        hit_top: Option<usize>,
        height: usize,
        now: f64,
    ) -> ScrollInput {
        let Some(list) = self.list.as_mut() else {
            return ScrollInput::Advance;
        };
        list.cancel_navigation();
        list.finish_filter(false, now);
        let input = list.select_row(row);
        // The hit identifies the displayed frame. Never use a command argument as
        // a scroll destination, even when a sequence was activated with the mouse.
        let scroll = list.scroll.y();
        let lines = list.selected_lines();
        if height > 0
            && hit_top == Some(scroll.first_cell())
            && lines.end > scroll.first_cell()
            && lines.start < scroll.position().ceil() as usize + height
        {
            let top = (scroll.position().round() as usize)
                .clamp((lines.start + 1).saturating_sub(height), lines.start);
            return ScrollInput::Position(top);
        }
        input
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::grid) enum HelpAction {
    Close,
    Filter,
    Cancel,
    Apply,
    Backspace,
    Paste,
    Count(u8),
    Scope(Scope),
    Adjacent(bool),
    Move(Move),
    Repeat(bool),
}
#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::grid) enum Move {
    Next,
    Previous,
    PageDown,
    PageUp,
    First,
    Last,
}

/// Help's only default assignments. The resolver owns prefixes, modes and repeat policy.
pub(in crate::grid) const HELP_KEYS: &[(&str, HelpAction)] = {
    use self::Move as Direction;
    use HelpAction::*;
    &[
        ("Ctrl+h", Adjacent(false)),
        ("Ctrl+Left", Adjacent(false)),
        ("Ctrl+l", Adjacent(true)),
        ("Ctrl+Right", Adjacent(true)),
        ("q", Close),
        ("/", Filter),
        ("Escape", Cancel),
        ("Enter", Apply),
        ("Backspace", Backspace),
        ("Ctrl+v", Paste),
        ("Cmd+v", Paste),
        ("j", Move(Direction::Next)),
        ("Down", Move(Direction::Next)),
        ("k", Move(Direction::Previous)),
        ("Up", Move(Direction::Previous)),
        ("PageDown", Move(Direction::PageDown)),
        ("PageUp", Move(Direction::PageUp)),
        ("g g", Move(Direction::First)),
        ("G", Move(Direction::Last)),
        ("n", Repeat(false)),
        ("N", Repeat(true)),
        ("0", Count(0)),
        ("1", Count(1)),
        ("2", Count(2)),
        ("3", Count(3)),
        ("4", Count(4)),
        ("5", Count(5)),
        ("6", Count(6)),
        ("7", Count(7)),
        ("8", Count(8)),
        ("9", Count(9)),
    ]
};

impl HelpAction {
    pub(in crate::grid) fn text(self) -> Option<bool> {
        match self {
            Self::Apply | Self::Backspace | Self::Paste => Some(true),
            Self::Cancel | Self::Scope(_) | Self::Adjacent(_) => None,
            _ => Some(false),
        }
    }
}

impl HelpList {
    pub(super) fn operate(&mut self, action: HelpAction, height: usize, now: f64) -> HelpCommand {
        use HelpCommand::{Close, FinishFilter, Ignore, Paste, Update};
        if action
            .text()
            .is_some_and(|text| text != self.is_filtering())
        {
            return Ignore;
        }
        if let HelpAction::Count(digit) = action {
            if self.count < 1000 && digit < 10 {
                self.count = self.count * 10 + usize::from(digit);
            }
            return Ignore;
        }
        let count = std::mem::take(&mut self.count);
        let rows = count.max(1) as isize;
        let input = match action {
            HelpAction::Scope(scope) => {
                if !self.select_scope(scope, now) {
                    return Ignore;
                }
                ScrollInput::Advance
            }
            HelpAction::Adjacent(right) => {
                if !self.select_scope(self.adjacent(right), now) {
                    return Ignore;
                }
                ScrollInput::Advance
            }
            HelpAction::Close => return Close,
            HelpAction::Paste => return Paste,
            HelpAction::Apply => return FinishFilter { cancel: false },
            HelpAction::Cancel if self.is_filtering() => return FinishFilter { cancel: true },
            HelpAction::Cancel => {
                self.finish_filter(true, now);
                ScrollInput::Advance
            }
            HelpAction::Backspace => {
                self.filter_backspace(now);
                ScrollInput::Advance
            }
            HelpAction::Filter => {
                self.start_filter();
                ScrollInput::Advance
            }
            HelpAction::Count(_) => return Ignore,
            HelpAction::Repeat(backward) => self.repeat_search(backward),
            HelpAction::Move(direction) => match direction {
                Move::First => self.select_row(count.saturating_sub(1)),
                Move::Last => self.select_row(if count == 0 {
                    self.len().saturating_sub(1)
                } else {
                    count - 1
                }),
                Move::Next => self.move_selection(rows),
                Move::Previous => self.move_selection(-rows),
                Move::PageUp => {
                    self.select_row(self.entry_at(self.selected_line().saturating_sub(height)))
                }
                Move::PageDown => {
                    let target = self.entry_at(self.selected_line().saturating_add(height));
                    self.select_row(target.max(self.selected + 1))
                }
            },
        };
        Update(input)
    }
}
