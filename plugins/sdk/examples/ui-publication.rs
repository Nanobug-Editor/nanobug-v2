//! A real negotiated publisher: two surfaces, immutable text, atomic state patches and receipts.
#![cfg(target_arch = "wasm32")]

use nanobug_plugin_sdk::{Input, Output, PluginEvent, ui::*};
use std::sync::Mutex;

struct State {
    publisher: UiPublisher,
    handles: [SurfaceHandle; 2],
    last: Option<UiReceipt>,
    receipts: u64,
    presented: Vec<u64>,
    clicks: u64,
    fault: u64,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);

fn text(version: u64) -> ResourceRef {
    ResourceRef {
        id: "document".into(),
        version,
        kind: ResourceKind::Text,
    }
}
fn publish(transaction: UiTransaction) -> Output {
    Output {
        ui: Some(Publication {
            transaction,
            observe_presented: true,
        }),
        ..Default::default()
    }
}

/// Plugin state observes confirmed baselines; it never guesses the host's drawing epoch.
fn run(input: Input) -> Output {
    let Some(grant) = &input.ui else {
        return Output::default();
    };
    let mut slot = STATE.lock().unwrap();
    if matches!(input.event, PluginEvent::Open) {
        let handles = [grant.surfaces[0], grant.surfaces[1]];
        let mut publisher = UiPublisher::new(handles);
        let tx = publisher
            .batch(|batch| {
                batch.resource(ResourceChange::Provide {
                    resource: text(1),
                    content: ResourceContent::Text("Initial source α\n".into()),
                })?;
                batch.snapshot(
                    handles[0],
                    NodeSpec::new("source", NodeKind::Editor)
                        .with_resource(ResourceSlot::Content, text(1)),
                )?;
                batch.snapshot(
                    handles[1],
                    NodeSpec::new("controls", NodeKind::Layout).with_children(vec![
                        NodeSpec::new("selection", NodeKind::Checkbox).with_props(NodeProps {
                            text: "Selected files".into(),
                            checked: Some(CheckState::Mixed),
                            action: Some("flip".into()),
                            ..Default::default()
                        }),
                        NodeSpec::new("commit", NodeKind::Button).with_props(NodeProps {
                            text: "Commit".into(),
                            enabled: false,
                            action: Some("flip".into()),
                            ..Default::default()
                        }),
                    ]),
                )
            })
            .unwrap();
        *slot = Some(State {
            publisher,
            handles,
            last: None,
            receipts: 0,
            presented: Vec::new(),
            clicks: 0,
            fault: 100,
        });
        return publish(tx);
    }
    let Some(state) = slot.as_mut() else {
        return Output::default();
    };
    match input.event {
        PluginEvent::UiPublication {
            notice: Notice::Receipt { receipt },
        } => {
            state.publisher.acknowledge(&receipt).unwrap();
            state.receipts += 1;
            let first = matches!(&receipt, UiReceipt::Accepted { id: 1, .. });
            state.last = Some(receipt);
            if first {
                let tx = state
                    .publisher
                    .batch(|batch| {
                        batch.resource(ResourceChange::Provide {
                            resource: text(2),
                            content: ResourceContent::Text(
                                "Updated source β\nSecond line\n".into(),
                            ),
                        })?;
                        batch.resource(ResourceChange::Release { resource: text(1) })?;
                        batch.patch(
                            state.handles[0],
                            vec![UiOp::BindResource {
                                node: "source".into(),
                                slot: ResourceSlot::Content,
                                resource: text(2),
                            }],
                        )?;
                        batch.patch(
                            state.handles[1],
                            vec![
                                UiOp::SetProps {
                                    node: "selection".into(),
                                    patch: NodePropsPatch {
                                        checked: Some(Property::Set(Some(CheckState::Checked))),
                                        ..Default::default()
                                    },
                                },
                                UiOp::SetProps {
                                    node: "commit".into(),
                                    patch: NodePropsPatch {
                                        enabled: Some(Property::Reset),
                                        ..Default::default()
                                    },
                                },
                            ],
                        )
                    })
                    .unwrap();
                return publish(tx);
            }
        }
        PluginEvent::UiPublication {
            notice: Notice::Presentation { id, observation },
        } => {
            if matches!(observation, Presentation::Presented { .. })
                && !state.presented.contains(&id)
            {
                state.presented.push(id);
            }
        }
        PluginEvent::Ui { action, .. } if action == "flip" => {
            state.clicks += 1;
            let tx = state
                .publisher
                .batch(|batch| {
                    // Retain the complete atomic surface set, including before first paint.
                    batch.patch(state.handles[0], Vec::new())?;
                    batch.patch(
                        state.handles[1],
                        vec![UiOp::SetProps {
                            node: "commit".into(),
                            patch: NodePropsPatch {
                                text: Some(Property::Set(format!("Clicked {}", state.clicks))),
                                ..Default::default()
                            },
                        }],
                    )
                })
                .unwrap();
            return publish(tx);
        }
        PluginEvent::Command { id, .. } if id == "state" => {
            return Output {
                service_value: Some(
                    serde_json::json!({ "sequence": state.publisher.sequence(state.handles[0]), "last": state.last, "receipts": state.receipts, "presented": state.presented, "clicks": state.clicks }),
                ),
                ..Default::default()
            };
        }
        PluginEvent::Command { id, .. } => {
            state.fault += 1;
            let mut tx = UiTransaction::snapshot(
                state.fault,
                state.handles[0],
                3,
                NodeSpec::new("invalid", NodeKind::Label),
            );
            // Faults cover the whole prior atomic batch, so headless validation does not
            // wait for a real paint lease before reaching the intended malformed field.
            tx.surfaces.push(SurfaceUpdate {
                surface: state.handles[1],
                sequence: 3,
                guards: Vec::new(),
                change: SurfaceChange::Patch {
                    base_sequence: 2,
                    operations: Vec::new(),
                },
            });
            match id.as_str() {
                "wrong-opening" => {
                    for update in &mut tx.surfaces {
                        update.surface.opening += 1000;
                    }
                }
                "wrong-base" => {
                    tx.surfaces[0].change = SurfaceChange::Patch {
                        base_sequence: 99,
                        operations: Vec::new(),
                    }
                }
                "wrong-layout" => tx.surfaces[0].guards.push(ViewGuard {
                    stream: "layout".into(),
                    version: u64::MAX,
                }),
                "wrong-document" => tx.surfaces[0].guards.push(ViewGuard {
                    stream: "document_revision".into(),
                    version: u64::MAX,
                }),
                "wrong-request" => tx.surfaces[0].guards.push(ViewGuard {
                    stream: "request:wrong-request".into(),
                    version: 0,
                }),
                "oversize" => {
                    if let SurfaceChange::Snapshot { root } = &mut tx.surfaces[0].change {
                        root.props.text = "x".repeat(8193);
                    }
                }
                "immutable" => tx.resources.push(ResourceChange::Provide {
                    resource: text(2),
                    content: ResourceContent::Text("mutated".into()),
                }),
                "atomic" => {
                    tx.surfaces[1].change = SurfaceChange::Patch {
                        base_sequence: 2,
                        operations: vec![UiOp::Remove {
                            node: "absent".into(),
                        }],
                    };
                }
                _ => return Output::default(),
            }
            return publish(tx);
        }
        _ => {}
    }
    Output::default()
}
nanobug_plugin_sdk::export_plugin!(run);
