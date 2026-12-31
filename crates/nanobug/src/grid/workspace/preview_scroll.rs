//! Shared page geometry for the Markdown preview and the caret documentation reader.
use nanobug::{
    animation::scroll::ScrollInput,
    commands::{Parameter, Type},
};
use serde::Deserialize;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Destination {
    Up,
    Down,
    PageUp,
    PageDown,
    HalfUp,
    HalfDown,
    First,
    Last,
}

#[derive(Deserialize)]
pub(super) struct Scroll {
    pub to: Destination,
}

#[derive(Deserialize)]
pub(super) struct Rows {
    pub rows: isize,
}

pub(super) const DEFAULTS: &[(&str, &[&str])] = &[
    ("up", &["k", "Up"]),
    ("down", &["j", "Down"]),
    ("page_up", &["PageUp", "Ctrl+b"]),
    ("page_down", &["PageDown", "Ctrl+f"]),
    ("half_up", &["Ctrl+u"]),
    ("half_down", &["Ctrl+d"]),
    ("first", &["g g", "Home"]),
    ("last", &["G", "End"]),
];

pub(super) fn parameter() -> Parameter {
    Parameter::new("to", Type::choices(DEFAULTS.iter().map(|&(name, _)| name)))
}

impl Destination {
    pub(super) fn input(self, page_rows: usize) -> ScrollInput {
        let page = page_rows as isize;
        let half = (page / 2).max(1);
        match self {
            Self::Up => ScrollInput::Wheel(-1),
            Self::Down => ScrollInput::Wheel(1),
            Self::PageUp => ScrollInput::Wheel(-page),
            Self::PageDown => ScrollInput::Wheel(page),
            Self::HalfUp => ScrollInput::Wheel(-half),
            Self::HalfDown => ScrollInput::Wheel(half),
            Self::First => ScrollInput::Position(0),
            Self::Last => ScrollInput::Position(usize::MAX),
        }
    }
}
