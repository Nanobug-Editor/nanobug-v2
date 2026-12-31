//! The window resolves current rows. The workspace owns bindings and command authority.
use super::{Action, Button};
use crate::ui::components::grid_text_field::FieldEdit;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::grid) enum Movement {
    Previous,
    Next,
    PageUp,
    PageDown,
    First,
    Last,
}

impl Movement {
    pub(super) fn delta(self, step: isize) -> isize {
        match self {
            Self::Previous => -1,
            Self::Next => 1,
            Self::PageUp => -step,
            Self::PageDown => step,
            Self::First => isize::MIN,
            Self::Last => isize::MAX,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::grid) enum LineEdit {
    Newline,
    Indent,
    Previous,
    Next,
    PageUp,
    PageDown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::grid) enum Intent {
    Move(Movement),
    SwapPane,
    Expand,
    Collapse,
    Activate,
    Choose(Option<usize>),
    Discard,
    Finish,
    Button(Button),
    Host(Action),
    Text(FieldEdit, bool),
    Line(LineEdit, bool),
    Copy,
    Cut,
    Paste,
    Node(usize),
    Scroll(Region, f32),
    Field(usize, bool),
    Executable(usize, Action),
    Caret(usize, Option<usize>, f32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::grid) enum Region {
    Tree,
    Form,
    Selector,
    Code,
}

pub(in crate::grid) type Legend<'a> = dyn Fn(Intent) -> Option<String> + 'a;
