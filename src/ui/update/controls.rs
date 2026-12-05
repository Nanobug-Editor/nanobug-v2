//! Small host controls use the same acknowledged declarations as plugin UI; drawing stays native.
use super::{HostPaint, HostView};
use nanobug_ui_model::NodeSpec;
use std::{cell::RefCell, sync::Arc};

pub(crate) struct ControlPublication<T> {
    view: RefCell<HostView<T>>,
}
impl<T> Default for ControlPublication<T> {
    fn default() -> Self {
        Self {
            view: RefCell::new(HostView::default()),
        }
    }
}
impl<T> ControlPublication<T> {
    /// The window prepares all dependent controls before exposing their common presentation.
    pub fn publish(&self, root: NodeSpec, data: Arc<T>) -> Arc<T> {
        self.view
            .borrow_mut()
            .publish(root, data, Vec::new())
            .expect("bounded host controls declaration")
    }
    pub fn begin_frame(&self) -> Option<HostPaint<T>> {
        self.view.borrow().begin_frame()
    }
}
