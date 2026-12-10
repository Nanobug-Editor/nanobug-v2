//! Cleanup checkboxes and their action share one pure derived value and one publication.
use crate::ui::update::{ControlPublication, HostPaint};
use nanobug_ui_model::{
    CheckState, NodeKind, NodeProps, NodeSpec,
    reactive::{Computed, State, batch},
};
use std::{cell::RefCell, sync::Arc};

#[derive(PartialEq)]
pub(in crate::grid) struct Cleanup {
    pub local: bool,
    pub credentials: bool,
    pub available: bool,
    pub enabled: bool,
}
#[derive(Default)]
struct Inputs {
    local: State<bool>,
    credentials: State<bool>,
    available: State<bool>,
}
#[derive(Default)]
pub(super) struct Controls {
    inputs: RefCell<Inputs>,
    derived: Computed<Cleanup>,
    publication: ControlPublication<Cleanup>,
}
impl Controls {
    pub fn reset(&self) {
        let mut inputs = self.inputs.borrow_mut();
        batch(|| {
            inputs.local.set(true).unwrap();
            inputs.credentials.set(false).unwrap();
        })
        .unwrap();
    }
    pub fn toggle(&self, credentials: bool) {
        let mut inputs = self.inputs.borrow_mut();
        let state = if credentials {
            &mut inputs.credentials
        } else {
            &mut inputs.local
        };
        state.set(!**state).unwrap();
    }
    pub fn view(&self, available: bool) -> Arc<Cleanup> {
        self.inputs.borrow_mut().available.set(available).unwrap();
        let inputs = self.inputs.borrow();
        let data = self
            .derived
            .get(|read| {
                let available = *read.state(&inputs.available);
                let local = *read.state(&inputs.local);
                let credentials = available && *read.state(&inputs.credentials);
                Ok(Cleanup {
                    local,
                    credentials,
                    available,
                    enabled: local || credentials,
                })
            })
            .expect("acyclic cleanup projection");
        let mut nodes = vec![checkbox("local", data.local)];
        if data.available {
            nodes.push(checkbox("credentials", data.credentials));
        }
        nodes.push(
            NodeSpec::new("clear", NodeKind::Button).with_props(NodeProps {
                text: nanobug::i18n::text("plugin_manager.cleanup_apply").into(),
                enabled: data.enabled,
                ..Default::default()
            }),
        );
        self.publication.publish(
            NodeSpec::new("cleanup", NodeKind::Layout).with_children(nodes),
            data,
        )
    }
    pub fn begin_frame(&self) -> Option<HostPaint<Cleanup>> {
        self.publication.begin_frame()
    }
}
fn checkbox(id: &str, value: bool) -> NodeSpec {
    NodeSpec::new(id, NodeKind::Checkbox).with_props(NodeProps {
        checked: Some(if value {
            CheckState::Checked
        } else {
            CheckState::Unchecked
        }),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reactive_cleanup_coalesces_before_paint_and_disables_empty_selection() {
        let controls = Controls::default();
        controls.reset();
        let initial = controls.view(false);
        assert!(initial.local && initial.enabled);
        assert!(Arc::ptr_eq(&initial, &controls.view(false)));
        controls.toggle(true);
        assert!(
            Arc::ptr_eq(&initial, &controls.view(false)),
            "hidden credentials are not dependencies"
        );
        assert!(controls.view(true).credentials);
        controls.toggle(false);
        controls.toggle(true);
        let none = controls.view(true);
        assert!(!none.local && !none.credentials && !none.enabled);
        // Consecutive local edits must coalesce rather than exhaust the unpainted queue.
        for _ in 0..1000 {
            controls.toggle(false);
            controls.view(true);
        }
        assert!(!controls.view(true).enabled);
        assert!(!controls.begin_frame().unwrap().finish());
        assert!(controls.begin_frame().is_none());
    }
}

impl super::ManagerWindow {
    pub(in crate::grid) fn reset_cleanup(&self) {
        self.controls.reset();
    }
    pub(in crate::grid) fn toggle_cleanup(&self, credentials: bool) {
        self.controls.toggle(credentials);
    }
    pub(in crate::grid) fn begin_controls_frame(&self) -> Option<HostPaint<Cleanup>> {
        self.controls.begin_frame()
    }
}
