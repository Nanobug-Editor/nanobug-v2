//! A preview's shaped resource and viewport are accepted and painted as one version.
use super::{MarkdownPreview, PreviewLayout};
use crate::ui::update::{HostPaint, HostView};
use gpui::{Bounds, Pixels};
use nanobug_ui_model::{
    NodeKind, NodeSpec, PreparedResource, ResourceKind, ResourceRef, ResourceSlot,
};
use std::{rc::Rc, sync::Arc};

pub(super) struct Snapshot {
    pub document: (u64, u64),
    pub bounds: Bounds<Pixels>,
    pub offset: Pixels,
    pub layout: Rc<PreviewLayout>,
}

impl Snapshot {
    pub fn matches(&self, preview: &MarkdownPreview) -> bool {
        self.document == preview.document
            && self.bounds == preview.bounds
            && self.offset == preview.offset
            && Rc::ptr_eq(&self.layout, &preview.layout)
    }
}

#[derive(Default)]
pub(super) struct Publication {
    view: HostView<Snapshot>,
    version: u64,
    error: Option<String>,
    document: Option<((u64, u64), ResourceRef)>,
}

impl Publication {
    /// Resource preparation is already complete; only immutable handles enter this transaction.
    pub fn frame(&mut self, preview: &MarkdownPreview) -> Result<Option<HostPaint<Snapshot>>, ()> {
        if self
            .view
            .accepted_ref()
            .is_none_or(|old| !old.matches(preview))
        {
            self.version += 1;
            let resource = ResourceRef {
                id: "markdown-layout".into(),
                version: self.version,
                kind: ResourceKind::Frame,
            };
            let document = self.document.as_ref().filter(|(old, _)| *old == preview.document).map(|(_, reference)| reference.clone()).unwrap_or(ResourceRef {
                id: "markdown-document".into(),
                version: self.version,
                kind: ResourceKind::Document,
            });
            let mut root = NodeSpec::new("markdown", NodeKind::Editor);
            root.resources
                .insert(ResourceSlot::Content, document.clone());
            root.resources
                .insert(ResourceSlot::Presentation, resource.clone());
            let snapshot = Snapshot {
                document: preview.document,
                bounds: preview.bounds,
                offset: preview.offset,
                layout: preview.layout.clone(),
            };
            self.document = Some((preview.document, document.clone()));
            // Rejection retains the previous frame and cannot create actionable new hit regions.
            if let Err(error) = self.view.publish(
                root,
                Arc::new(snapshot),
                vec![
                    PreparedResource {
                        reference: document,
                        bytes: 16,
                    },
                    PreparedResource {
                        reference: resource,
                        bytes: preview.layout.retained_bytes(),
                    },
                ],
            ) {
                self.error = Some(error);
                return Err(());
            }
        }
        Ok(self.view.begin_frame())
    }

    pub fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }

    pub fn is_displayed(&self, preview: &MarkdownPreview) -> bool {
        self.view
            .displayed()
            .is_some_and(|shown| shown.matches(preview))
    }

    #[cfg(test)]
    pub fn displayed_version(&self) -> Option<(u64, u64)> {
        self.view.displayed().map(|data| data.document)
    }
}
