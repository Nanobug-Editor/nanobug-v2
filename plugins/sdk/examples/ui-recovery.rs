//! A real worker fixture for bounded backpressure, resynchronization and close control.
#![cfg(target_arch = "wasm32")]

use nanobug_plugin_sdk::{
    Input, Output, PluginEvent,
    panel::{Panel, PanelPublisher},
    ui::*,
};
use std::sync::Mutex;

struct State {
    publisher: PanelPublisher,
    counter: u64,
    last: Option<UiTransaction>,
    receipts: Vec<UiReceipt>,
    ready: usize,
    maintenance: usize,
    keep_maintenance: bool,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);

fn panel(counter: u64) -> Panel {
    serde_json::from_value(serde_json::json!({
        "id":"recovery", "layout":{"type":"pane","id":"value"},
        "panes":[{"id":"value","title":"Recovery","content":{"type":"label","text":counter.to_string()}}]
    })).unwrap()
}

fn output(state: &mut State, transaction: Option<UiTransaction>) -> Output {
    if let Some(tx) = &transaction {
        state.last = Some(tx.clone());
    }
    Output {
        ui: transaction.map(|transaction| Publication {
            transaction,
            observe_presented: false,
        }),
        ui_maintenance: state.keep_maintenance || state.publisher.maintenance_pending(),
        ..Default::default()
    }
}

/// Faults mutate only the wire copy, preserving the SDK's exact pending retry baseline.
fn run(input: Input) -> Output {
    let Some(grant) = input.ui else {
        return Output::default();
    };
    let mut slot = STATE.lock().unwrap();
    if matches!(input.event, PluginEvent::Open) {
        *slot = Some(State {
            publisher: PanelPublisher::new(grant.surfaces[0]),
            counter: 0,
            last: None,
            receipts: Vec::new(),
            ready: 0,
            maintenance: 0,
            keep_maintenance: false,
        });
        let state = slot.as_mut().unwrap();
        let transaction = state.publisher.update_current(panel(0)).unwrap();
        return output(state, transaction);
    }
    let Some(state) = slot.as_mut() else {
        return Output::default();
    };
    match input.event {
        PluginEvent::UiPublication { notice } => {
            let tx = match notice {
                Notice::Receipt { receipt } => {
                    if state.receipts.len() == 256 {
                        state.receipts.remove(0);
                    }
                    state.receipts.push(receipt.clone());
                    state.publisher.acknowledge(&receipt).unwrap()
                }
                Notice::Ready { id } => {
                    state.ready += 1;
                    state.publisher.ready(id)
                }
                Notice::Maintenance => {
                    state.maintenance += 1;
                    state.publisher.maintain();
                    None
                }
                _ => None,
            };
            let mut result = output(state, tx);
            result.open_file = Some("control-must-not-open.txt".into());
            result.draft_edit = Some(nanobug_plugin_sdk::DraftEdit {
                expected: input.draft,
                text: "control-must-not-write-draft".into(),
            });
            result
        }
        PluginEvent::Command { id, .. } => {
            if id == "state" {
                return Output {
                    service_value: Some(serde_json::json!({
                        "counter":state.counter, "last":state.last.as_ref().map(|tx| tx.id),
                        "receipts":state.receipts, "ready":state.ready, "maintenance":state.maintenance,
                    })),
                    ..Default::default()
                };
            }
            if id == "crash" {
                panic!("intentional worker failure");
            }
            if id == "maintenance" {
                state.keep_maintenance = true;
                return output(state, None);
            }
            if id == "duplicate" {
                return output(state, state.last.clone());
            }
            state.counter += 1;
            let mut tx = state
                .publisher
                .update_current(panel(state.counter))
                .unwrap();
            if let Some(tx) = &mut tx {
                match id.as_str() {
                    "break-base" => {
                        tx.surfaces[0].change = SurfaceChange::Patch {
                            base_sequence: u64::MAX,
                            operations: Vec::new(),
                        }
                    }
                    "stale" => tx.surfaces[0].surface.opening += 100,
                    "reject" => {
                        tx.surfaces[0].change = SurfaceChange::Snapshot {
                            root: NodeSpec::new("bad", NodeKind::Label).with_props(NodeProps {
                                text: "x".repeat(8193),
                                ..Default::default()
                            }),
                        }
                    }
                    _ => {}
                }
            }
            let mut result = output(state, tx);
            if id == "navigate" {
                result.open_file = Some("target.txt".into());
            }
            result
        }
        _ => Output::default(),
    }
}
nanobug_plugin_sdk::export_plugin!(run);
