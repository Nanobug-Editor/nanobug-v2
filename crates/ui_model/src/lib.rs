//! Pure, owner-scoped UI transactions. This crate has no window, filesystem or event loop.

mod fingerprint;
mod identity;
mod structure;
pub use identity::EntityIdentities;
mod frame;
mod model;
mod path;
pub use path::display_path;
mod publisher;
mod rows;
mod runtime;
mod store;
pub use frame::PublishedFrame;
pub use publisher::{UiBatch, UiPublisher};
pub use rows::{RowOverlay, RowStates};
pub use runtime::*;

pub use model::*;
pub use store::{SceneStore, SurfaceScene};

/// Experimental capability; the public plugin API version is unchanged.
pub const CONTRACT: &str = "ui-update-1";

pub mod menu;
pub mod panel;
pub mod reactive;
