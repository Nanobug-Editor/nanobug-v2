//! A whole native grid is an immutable resource, never a virtual node per character.
use super::PanelData;
use crate::ui::update::{HostPaint, HostView};
use nanobug_ui_model::{
    NodeKind, NodeSpec, PreparedResource, ResourceKind, ResourceRef, ResourceSlot,
};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Publication {
    view: HostView<PanelData>,
    version: u64,
    document: Option<((u64, u64), ResourceRef)>,
    syntax: Option<((u64, u64, u64), ResourceRef)>,
    terminal: Option<((u64, u64), ResourceRef)>,
}

impl Publication {
    /// Coalesce unchanged projections; geometry, palette and animation belong to this version too.
    pub(super) fn publish(&mut self, data: &PanelData) -> Arc<PanelData> {
        if let Some(previous) = self.view.accepted()
            && previous.backdrop_revision == data.backdrop_revision
            && Arc::ptr_eq(&previous.frame, &data.frame)
            && previous.waves == data.waves
        {
            return previous;
        }
        self.version += 1;
        let comparison = data
            .frame
            .document
            .is_some_and(|binding| binding.comparison.is_some());
        let resource = ResourceRef {
            id: if comparison {
                "comparison-frame"
            } else {
                "grid-frame"
            }
            .into(),
            version: self.version,
            kind: if comparison {
                ResourceKind::Comparison
            } else {
                ResourceKind::Frame
            },
        };
        let mut root = NodeSpec::new(
            "grid",
            if data.frame.terminal.is_some() {
                NodeKind::Terminal
            } else if comparison {
                NodeKind::Comparison
            } else if data.frame.document.is_some() {
                NodeKind::Editor
            } else {
                NodeKind::Layout
            },
        );
        root.resources.insert(
            if data.frame.document.is_some() || data.frame.terminal.is_some() {
                ResourceSlot::Presentation
            } else {
                ResourceSlot::Content
            },
            resource.clone(),
        );
        let mut prepared = Vec::with_capacity(3);
        if let Some(binding) = data.frame.terminal {
            let reference = self
                .terminal
                .as_ref()
                .filter(|(old, _)| *old == binding)
                .map(|(_, r)| r.clone())
                .unwrap_or(ResourceRef {
                    id: "terminal-binding".into(),
                    version: self.version,
                    kind: ResourceKind::Terminal,
                });
            root.resources
                .insert(ResourceSlot::Content, reference.clone());
            prepared.push(PreparedResource {
                reference: reference.clone(),
                bytes: 16,
            });
            self.terminal = Some((binding, reference));
        } else {
            self.terminal = None;
        }
        if let Some(binding) = data.frame.document {
            // Host-authorized bindings retain only identity. Visible text/colors live in Frame;
            // retaining DocumentContent here would force a full copy on the next local keystroke.
            let document = (binding.opening, binding.revision);
            let syntax = (binding.opening, binding.revision, binding.syntax);
            // Registrations are monotonic even when returning to a previously released document.
            // The actual source versions remain independent in the immutable Frame binding.
            let document_ref = self
                .document
                .as_ref()
                .filter(|(old, _)| *old == document)
                .map(|(_, r)| r.clone())
                .unwrap_or(ResourceRef {
                    id: "document-binding".into(),
                    version: self.version,
                    kind: ResourceKind::Document,
                });
            let syntax_ref = self
                .syntax
                .as_ref()
                .filter(|(old, _)| *old == syntax)
                .map(|(_, r)| r.clone())
                .unwrap_or(ResourceRef {
                    id: "syntax-binding".into(),
                    version: self.version,
                    kind: ResourceKind::Syntax,
                });
            self.document = Some((document, document_ref.clone()));
            self.syntax = Some((syntax, syntax_ref.clone()));
            for (slot, reference) in [
                (ResourceSlot::Content, document_ref),
                (ResourceSlot::Syntax, syntax_ref),
            ] {
                root.resources.insert(slot, reference.clone());
                prepared.push(PreparedResource {
                    reference,
                    bytes: std::mem::size_of_val(&binding),
                });
            }
        } else {
            self.document = None;
            self.syntax = None;
        }
        // Only visible rows are retained. Count text allocations as well as cell structures.
        let bytes = data
            .frame
            .rows
            .iter()
            .chain(data.frame.labels.iter().flatten().map(|l| &l.text))
            .map(|row| {
                std::mem::size_of_val(row.cells.as_slice())
                    + row.cells.iter().map(|cell| cell.text.len()).sum::<usize>()
                    + std::mem::size_of_val(row.positions.as_slice())
            })
            .sum::<usize>();
        prepared.push(PreparedResource {
            reference: resource,
            bytes,
        });
        self.view
            .publish(root, Arc::new(data.clone()), prepared)
            .expect("bounded visible native grid projection")
    }

    pub(super) fn begin_frame(&self) -> Option<HostPaint<PanelData>> {
        self.view.begin_frame()
    }

    pub(super) fn displayed(&self) -> Option<Arc<PanelData>> {
        self.view.displayed()
    }

    #[cfg(all(test, windows))]
    pub(super) fn painted_at(&self) -> Option<std::time::Instant> {
        self.view.painted_at()
    }
    #[cfg(all(test, windows))]
    pub(super) fn presented_times(&self) -> Option<(std::time::Instant, std::time::Instant)> {
        self.view.presented_times()
    }
}
