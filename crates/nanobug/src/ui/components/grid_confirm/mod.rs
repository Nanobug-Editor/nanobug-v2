//! Position confirmation actions in a frame and resolve clicks in workspace cells.

mod choices;
mod layout;
pub(crate) use choices::GridConfirm;
pub(crate) use layout::{ConfirmLayout, ConfirmRow};

#[cfg(test)]
mod tests;
