//! Bounded UI publication and frame coordination; business windows keep their own state.

mod runtime;
pub(crate) use runtime::*;
mod native;
mod retained;
mod host;
mod controls;
mod list;
mod frame;
pub(crate) use frame::FrameRequest;
pub(crate) use list::{ListFrame,ListPublication,list_identity};
pub(crate) use controls::ControlPublication;
pub(crate) use host::{HostPaint, HostView};
pub(crate) use retained::retained_epoch;
pub(crate) use native::{NativePublication, PaintCompletion};

#[cfg(test)]
mod tests;
