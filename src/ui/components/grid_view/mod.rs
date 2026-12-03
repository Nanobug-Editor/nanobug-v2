//! Shared scroll state and clipped cell geometry for native grid views.

mod geometry;
mod view;

pub(crate) use geometry::ViewRows;
pub(crate) use nanobug::animation::scroll::ScrollMode;
pub(crate) use view::GridView;

#[cfg(test)]
mod tests;
