//! Parsed line edits shared by the standalone model and command hosts.
//! Rows are zero-based and half-open. `after` is a boundary before or after a line.
use super::{Action, MAX_COLUMNS, Register, Vim};
use crate::Substitution;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineEdit {
    pub rows: Range<usize>,
    pub operation: LineOperation,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(untagged)]
pub enum LineOperation {
    Sort {
        options: String,
        reverse: bool,
    },
    Retab {
        width: usize,
        indent_only: bool,
        force: bool,
    },
    Move {
        after: usize,
    },
    Copy {
        after: usize,
    },
    Replace(Substitution),
}

impl Vim {
    /// Primary editors hand parsed Ex edits back to their dispatcher.
    pub fn route_line_edits(&mut self, enabled: bool) {
        self.host_line_edits = enabled;
    }

    pub(crate) fn delegates_line_edits(&self) -> bool {
        // A :global command maintains its own row identities and undo scope.
        self.host_line_edits && self.ex_lines.is_none()
    }

    pub(super) fn line_operation(
        &mut self,
        rows: Range<usize>,
        operation: LineOperation,
        register: &Register,
    ) -> Action {
        let edit = LineEdit { rows, operation };
        if self.delegates_line_edits() {
            Action::LineEdit(edit)
        } else {
            self.apply_line_edit(edit, register);
            Action::None
        }
    }

    /// Apply one operation to the current document, without interpreting an Ex line.
    pub fn apply_line_edit(&mut self, edit: LineEdit, register: &Register) {
        let LineEdit { rows, operation } = edit;
        if rows.is_empty() || rows.end > self.line_count() {
            self.ex_argument_error("range");
            return;
        }
        match operation {
            LineOperation::Sort { options, reverse } => self.ex_sort(rows, &options, reverse),
            LineOperation::Retab {
                width,
                indent_only,
                force,
            } => {
                if width > MAX_COLUMNS {
                    self.ex_argument_error("width");
                    return;
                }
                self.ex_retab(rows, width, indent_only, force, register);
            }
            LineOperation::Move { after } | LineOperation::Copy { after } => {
                if after > self.line_count() {
                    self.ex_argument_error("after");
                    return;
                }
                self.ex_transfer_lines(
                    rows,
                    after,
                    matches!(operation, LineOperation::Move { .. }),
                );
            }
            LineOperation::Replace(command) => {
                let confirm = command.confirm;
                self.substitute(rows, command, confirm);
            }
        }
    }
}
