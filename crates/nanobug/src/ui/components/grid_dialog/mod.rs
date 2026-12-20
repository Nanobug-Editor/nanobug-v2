//! A task dialog positioned inside a grid viewport.

mod backdrop;
mod feather;
mod layout;
mod mask;
pub(crate) use feather::{Feather, FeatherSettings};

pub(crate) use mask::{FeatherClip, PopupMask, PopupRegion, exposed_regions};

pub(crate) use layout::GridDialog;
