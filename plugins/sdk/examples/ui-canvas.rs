//! Negotiated Canvas fixture with prepared image reuse and atomic invalid-scene rejection.
#![cfg(target_arch = "wasm32")]

use nanobug_plugin_sdk::{
    Input, Output, PluginEvent,
    canvas::{Canvas, Draw, Hit},
    ui::*,
};
use std::sync::Mutex;
struct State {
    publisher: UiPublisher,
    handle: SurfaceHandle,
    version: u64,
    receipt: Option<UiReceipt>,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);

fn reference(version: u64) -> ResourceRef {
    ResourceRef {
        id: "drawing".into(),
        version,
        kind: ResourceKind::Canvas,
    }
}
fn scene(version: u64, invalid: bool) -> Canvas {
    Canvas {
        viewport: invalid.then_some(u64::MAX),
        draw: vec![Draw::Svg {
            bounds: [16., 16., 80., 64.],
            asset: "image.svg".into(),
            color: if version.is_multiple_of(2) {
                0x55ffaaff
            } else {
                0xffaa55ff
            },
            scale: None,
            rotation: None,
            offset: None,
            transform: None,
        }],
        hits: vec![Hit {
            bounds: [16., 16., 80., 64.],
            action: "reuse".into(),
        }],
        ..Default::default()
    }
}
fn run(input: Input) -> Output {
    let Some(grant) = input.ui else {
        return Output::default();
    };
    let mut slot = STATE.lock().unwrap();
    if matches!(input.event, PluginEvent::Open) {
        *slot = Some(State {
            publisher: UiPublisher::new([grant.surfaces[0]]),
            handle: grant.surfaces[0],
            version: 0,
            receipt: None,
        });
    }
    let Some(state) = slot.as_mut() else {
        return Output::default();
    };
    if let PluginEvent::UiPublication {
        notice: Notice::Receipt { receipt },
    } = input.event
    {
        let _ = state.publisher.acknowledge(&receipt);
        state.receipt = Some(receipt);
        return Output::default();
    }
    let id = match &input.event {
        PluginEvent::Command { id, .. } => id.as_str(),
        PluginEvent::Ui { action, .. } => action.as_str(),
        PluginEvent::Open => "new",
        _ => return Output::default(),
    };
    if id == "state" {
        return Output {
            service_value: Some(serde_json::json!({"receipt":state.receipt})),
            ..Default::default()
        };
    }
    let version = state.version;
    let handle = state.handle;
    let transaction = state
        .publisher
        .batch(|batch| {
            if id == "reuse" {
                return batch.patch(
                    handle,
                    vec![UiOp::SetProps {
                        node: "canvas".into(),
                        patch: NodePropsPatch {
                            selected: Some(Property::Set(true)),
                            ..Default::default()
                        },
                    }],
                );
            }
            let next = version + 1;
            batch.resource(ResourceChange::Provide {
                resource: reference(next),
                content: canvas_content(&scene(next, id == "invalid"))?,
            })?;
            if version > 0 {
                batch.resource(ResourceChange::Release {
                    resource: reference(version),
                })?;
            }
            batch.snapshot(
                handle,
                NodeSpec::new("canvas", NodeKind::Canvas)
                    .with_resource(ResourceSlot::Content, reference(next)),
            )
        })
        .unwrap();
    if id != "reuse" && id != "invalid" {
        state.version += 1;
    }
    Output {
        ui: Some(Publication {
            transaction,
            observe_presented: true,
        }),
        ..Default::default()
    }
}
nanobug_plugin_sdk::export_plugin!(run);
