//! Compile for wasm32-unknown-unknown. Loaded by the native command round-trip tests.
#![cfg(target_arch = "wasm32")]

use nanobug_plugin_sdk::{
    Input, Output, PluginEvent, Service, ServiceRequest,
    commands::{Request, Target},
};
use serde_json::json;

nanobug_plugin_sdk::export_plugin!(run);

// Each live WASM instance retains its own history. Only a separate user command reads it.
thread_local! {
    static NOTICES: std::cell::RefCell<Vec<serde_json::Value>> = const { std::cell::RefCell::new(Vec::new()) };
    static MENU: std::cell::RefCell<Option<nanobug_plugin_sdk::panel::ContextMenu>> = const { std::cell::RefCell::new(None) };
}

fn registration(id: &str, key: &str) -> Request {
    Request::Register {
        id: id.into(),
        title: "Runtime echo".into(),
        key: Some(key.into()),
        contexts: Default::default(),
        api: nanobug_plugin_sdk::commands::Declaration {
            access: nanobug_plugin_sdk::commands::Access::User,
            aliases: vec!["runtime-alias".into()],
            result: nanobug_plugin_sdk::commands::Kind::Json,
            ..Default::default()
        },
    }
}

fn checkbox_panel(toggle: Option<&str>) -> nanobug_plugin_sdk::GridSurface {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeSet;
    thread_local! {
        static REVISION: Cell<u64> = const { Cell::new(0) };
        static CHECKED: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
    }
    let revision = REVISION.get() + 1;
    REVISION.set(revision);
    let rows = CHECKED.with_borrow_mut(|checked| {
        if let Some(id) = toggle
            && !checked.remove(id)
        {
            checked.insert(id.to_owned());
        }
        ["a", "b", "c"].map(|id| {
            let state = if checked.contains(id) {
                "checked"
            } else {
                "unchecked"
            };
            json!({"id":id, "text":id.to_uppercase(), "checkbox":state})
        })
    });
    serde_json::from_value(json!({
        "title":"Choices", "panel":{
            "id":"choices","revision":revision,"focus":"rows","focus_revision":2,
            "layout":{"type":"pane","id":"rows"},
            "list_snapshots":{"rows":{"revision":revision + 2,"retain_rows":false}},
            "panes":[{"id":"rows","title":"Choices","content":{
                "type":"list","selected":toggle.unwrap_or("b"),"on_select":"select","rows":rows},
                "bindings":[{"key":"Checkbox","action":"mark"},{"key":"s","action":"mark"}]}]
        }
    }))
    .unwrap()
}

fn run(input: Input) -> Output {
    let mut output = Output::default();
    match input.event {
        event @ (PluginEvent::Open | PluginEvent::SettingsChanged)
            if input.settings.get("reject").and_then(|v| v.as_bool()) == Some(true) =>
        {
            output.settings_error = Some(if matches!(event, PluginEvent::Open) {
                "Initial settings rejected".into()
            } else {
                "Retried settings rejected".into()
            });
        }
        PluginEvent::Command { id, .. } if matches!(id.as_str(), "legacy" | "legacy-canvas") => {
            output.surface = Some(nanobug_plugin_sdk::GridSurface {
                title: "Original UI".into(),
                input: Some(String::new()),
                canvas: (id == "legacy-canvas").then(|| {
                    serde_json::from_value(json!({
                        "hits":[
                            {"bounds":[10.,20.,40.,40.],"action":"overlap"},
                            {"bounds":[60.,20.,40.,40.],"action":"button"}
                        ],
                        "interaction":{
                            "pointer":[{"bounds":[10.,20.,40.,40.],"mouse_down":"pressed","mouse_up":"released"}],
                            "keys":[{"key":"f2","action":"invoke"}]
                        }
                    })).unwrap()
                }),
                ..Default::default()
            });
        }
        PluginEvent::Ui { action, argument }
            if matches!(
                action.as_str(),
                "overlap" | "pressed" | "released" | "button" | "invoke"
            ) =>
        {
            NOTICES.with(|v| v.borrow_mut().push(json!([action, argument])));
        }
        PluginEvent::Ui { action, argument } if action == "submit" => {
            NOTICES.with(|v| v.borrow_mut().push(json!([action, argument, input.draft])));
        }
        PluginEvent::DocumentChanged
            if input.document.as_ref().is_some_and(|d| d.text == "publish") =>
        {
            output.surface = Some(
                serde_json::from_value(json!({
                    "title":"Background", "panel":{
                        "id":"background", "revision":1, "focus":"list",
                        "layout":{"type":"pane","id":"list"},
                        "panes":[{"id":"list","title":"Background","content":{"type":"list",
                            "rows":[{"id":"a","text":"Updated"}]}}]
                    }
                }))
                .unwrap(),
            );
        }
        PluginEvent::Command { id, argument } if id == "workspace" => {
            output.services.push(ServiceRequest {
                token: 59,
                operation: Service::Workspace {
                    request: serde_json::from_value(argument["request"].clone()).unwrap(),
                },
            });
        }
        PluginEvent::Command { id, .. } if id == "panel-comparison" => {
            use nanobug_plugin_sdk::{
                GridSurface,
                comparison::{ComparisonPane, three_way},
                panel::{Panel, TextDocument},
            };
            let pane = |id: &str, value: &str| {
                ComparisonPane::new(
                    id,
                    id,
                    TextDocument {
                        id: id.into(),
                        text: format!("first line\n{value}\nlast line\n"),
                        ..Default::default()
                    },
                )
            };
            let view = three_way(
                pane("left", "new value"),
                pane("result", "new value"),
                pane("right", "old value"),
                "comparison",
            );
            output.surface = Some(GridSurface {
                title: "Comparison".into(),
                panel: Some(Panel {
                    id: "comparison".into(),
                    focus: Some("left".into()),
                    layout: view.layout,
                    panes: view.panes,
                    ..Default::default()
                }),
                ..Default::default()
            });
        }
        PluginEvent::Command { id, argument } if id == "publish-panel" => {
            use nanobug_plugin_sdk::panel::Panel;
            let panel = serde_json::from_value::<Panel>(argument["panel"].clone())
                .ok()
                .filter(|panel| panel.validate().is_ok());
            output.service_value = Some(json!(panel.is_some()));
            if let Some(panel) = panel {
                MENU.set(panel.context_menu.clone());
                output.surface = Some(nanobug_plugin_sdk::GridSurface {
                    title: "Native bridge".into(),
                    panel: Some(panel),
                    ..Default::default()
                });
            }
        }
        PluginEvent::Command { id, .. } if id == "panel-menu" => {
            output.surface = Some(serde_json::from_value(json!({
                "title":"Menu", "panel":{
                    "id":"menus", "revision":1, "focus":"list", "layout":{"type":"pane","id":"list"},
                    "panes":[{"id":"list","title":"Entries","content":{"type":"list","selected":"a",
                        "rows":[{"id":"a","text":"Alpha"},{"id":"b","text":"Bravo"}]}}],
                    "context_menu":{
                        "id":7,"source":"list","target":{"pinned":"b"},
                        "anchor":{"type":"selection","row":"b"}, "on_close":"menu-close",
                        "tree":{"root":"root","levels":{
                            "root":{"title":"Main","items":[
                                {"id":"submenu","label":"Submenu","kind":{"kind":"submenu","menu":"more"}},
                                {"id":"top","label":"Top","mnemonic":"M","kind":{"kind":"action","action":"menu-use"}}
                            ]},
                            "more":{"title":"More","items":[
                                {"id":"locked","label":"Unavailable","mnemonic":"U","enabled":false,"kind":{"kind":"action","action":"menu-use"}},
                                {"id":"other","label":"Other","kind":{"kind":"action","action":"menu-use"}},
                                {"id":"child","label":"More","mnemonic":"M","kind":{"kind":"action","action":"menu-use","argument":{"slot":2}}}
                            ]}
                        }}
                    }
                }
            })).unwrap());
            let panel = output.surface.as_ref().and_then(|view| view.panel.as_ref());
            MENU.set(panel.and_then(|panel| panel.context_menu.clone()));
        }
        PluginEvent::Ui { action, argument }
            if matches!(action.as_str(), "menu-use" | "menu-close" | "close") =>
        {
            let accepted = MENU.with_borrow(|menu| {
                menu.as_ref()
                    .is_some_and(|menu| menu.validates_action(&action, &argument))
            });
            NOTICES.with(|v| v.borrow_mut().push(json!([action, argument, accepted])));
        }
        PluginEvent::Command { id, .. } if id == "panel-list" => {
            output.surface = Some(serde_json::from_value(json!({
                "title": "Native bridge", "panel": {
                    "id": "lists", "revision": 1, "focus":"list",
                    "selection_groups":{"list":"list"}, "metadata_actions":["inspect"],
                    "layout":{"type":"split","axis":"horizontal","children":[
                        {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"list"}},
                        {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"body"}}
                    ]},
                    "panes":[
                        {"id":"list","title":"&Entries","on_focus":"section","bindings":[
                            {"key":"e","action":"section","argument":{"target":"list"}},
                            {"key":"d","action":"section","argument":{"target":"body"}},
                            {"key":"m","action":"inspect"},{"key":"ContextMenu","action":"inspect"},
                            {"key":"s","action":"one"},{"key":"S","action":"two"},{"key":"G","action":"@ignore"}
                        ],"content":{"type":"list","selected":"a","on_activate":"enter",
                            "rows":[{"id":"a","text":"Alpha"},{"id":"b","text":"Bravo"},{"id":"c","text":"Charlie"}]}},
                        {"id":"body","title":"&Details","on_focus":"section","bindings":[
                            {"key":"e","action":"section","argument":{"target":"list"}},
                            {"key":"d","action":"section","argument":{"target":"body"}}
                        ],"content":{"type":"text","document":{
                            "id":"preview","revision":1,"read_only":true,"text":"one\ntwo\nthree"
                        }}}
                    ]
                }
            })).unwrap());
        }
        PluginEvent::Command { id, .. } if id == "panel-checkbox" => {
            output.surface = Some(checkbox_panel(None));
        }
        PluginEvent::Ui { action, argument } if matches!(action.as_str(), "select" | "mark") => {
            if action == "mark" {
                output.surface = Some(checkbox_panel(argument["id"].as_str()));
            }
            NOTICES.with(|v| v.borrow_mut().push(json!([action, argument])));
        }
        PluginEvent::Ui { action, argument }
            if matches!(action.as_str(), "inspect" | "enter" | "one" | "two") =>
        {
            NOTICES.with(|v| {
                v.borrow_mut().push(json!([
                    action,
                    argument.get("selected"),
                    argument.get("selected_ids")
                ]))
            });
        }
        PluginEvent::Command { id, .. }
            if matches!(
                id.as_str(),
                "panel" | "panel-replace" | "panel-sync" | "panel-stale"
            ) =>
        {
            let (revision, text) = match id.as_str() {
                "panel-replace" => (2, "replacement"),
                "panel-sync" => (3, "replacement"),
                "panel-stale" => (4, "obsolete"),
                _ => (1, "original"),
            };
            output.surface = Some(
                serde_json::from_value(json!({
                    "title": "Native bridge", "panel": {
                        "id": "bridge", "revision": revision, "focus": "body",
                        "layout": {"type": "pane", "id": "body"},
                        "panes": [{
                            "id": "body", "title": "Native",
                            "bindings": [
                                {"key": "m", "action": "choose"},
                                {"key": "o", "action": "open"},
                                {"key": "b", "action": "both"},
                                {"key": "v", "action": "view"}
                            ],
                            "content": {"type": "text", "document": {
                                "id": "document", "revision": revision, "expected_revision": 0,
                                "text": text, "on_change": "change"
                            }}
                        }]
                    }
                }))
                .unwrap(),
            );
        }
        PluginEvent::Ui { action, .. } if matches!(action.as_str(), "open" | "both" | "view") => {
            let path = format!("{action}.txt");
            if action != "view" {
                output.open_file = Some(path.clone());
            }
            if action != "open" {
                let id = if action == "view" { 10 } else { 11 };
                output.surface = Some(serde_json::from_value(json!({
                    "title": "Native bridge", "panel": {
                        "id": "bridge", "revision": id,
                        "layout": {"type": "pane", "id": "body"},
                        "panes": [{"id":"body", "title":"Native", "content":{"type":"label", "text":"Open"}}],
                        "open_file": {"id": id, "path": path}
                    }
                })).unwrap());
            }
        }
        PluginEvent::Ui { action, argument } if matches!(action.as_str(), "change" | "choose") => {
            NOTICES.with(|v| v.borrow_mut().push(json!({
                "action":action, "text":argument.get("text"), "revision":argument["document_revision"]
            })));
            output.services.push(ServiceRequest {
                token: 58,
                operation: Service::Workspace {
                    request: nanobug_plugin_sdk::WorkspaceRequest::ChooseDirectory {
                        initial: None,
                    },
                },
            });
        }
        PluginEvent::Command { id, argument } if id == "listen" => {
            output.await_service = true;
            output.services.push(ServiceRequest {
                token: 15,
                operation: Service::Command {
                    request: serde_json::from_value(argument["subscription"].clone()).unwrap(),
                },
            });
        }
        PluginEvent::Command { id, .. } if id == "notices" => {
            output.service_value = Some(NOTICES.with(|v| json!(v.take())));
        }
        PluginEvent::Command { id, argument } if id == "menu-capture" => {
            // Test only the marker, never retain the host's filesystem path.
            let selected = argument["context"]["paths"][0]
                .as_str()
                .is_some_and(|path| path.ends_with("/menu-a.txt"));
            NOTICES.with(|v| v.borrow_mut().push(json!(selected)));
        }
        PluginEvent::BeforeSave { subscription } => {
            use nanobug_plugin_sdk::commands::SaveDecision;
            NOTICES.with(|v| {
                v.borrow_mut().push(json!({
                    "check":subscription,
                    "text":input.document.as_ref().map(|doc| &doc.text),
                    "has_path":input.document.as_ref().is_some_and(|doc| doc.path.is_some()),
                }))
            });
            output.save_decision = match subscription.as_str() {
                "warn" => Some(SaveDecision::Warn),
                "veto" => Some(SaveDecision::Veto),
                "empty" => None,
                "slow" => {
                    // Exercise an actual slow business callback within the guest fuel budget.
                    let mut value = 1u32;
                    for iteration in 1..1_500_000u32 {
                        value = std::hint::black_box(
                            value.wrapping_mul(17).wrapping_add(55) % iteration,
                        );
                    }
                    Some(SaveDecision::Veto)
                }
                _ => Some(SaveDecision::Allow),
            };
            // The preflight is strictly read-only, even if the same module can format.
            output.edits.push(nanobug_plugin_sdk::Edit {
                start: 0,
                end: 0,
                text: "invalid".into(),
            });
        }
        PluginEvent::Format { .. } => {
            NOTICES.with(|v| v.borrow_mut().push(json!("format")));
            output.edits.push(nanobug_plugin_sdk::Edit {
                start: 0,
                end: 0,
                text: "formatted ".into(),
            });
        }
        event @ PluginEvent::CommandCompleted { .. } => {
            if matches!(&event, PluginEvent::CommandCompleted {subscription,..} if subscription=="pressure")
            {
                for iteration in 0..300_000u32 {
                    std::hint::black_box(iteration);
                }
            }
            NOTICES.with(|v| {
                v.borrow_mut().push(json!({
                    "notice":event, "document":input.document, "other":input.open_documents
                }))
            });
            // A notification has no implicit gesture, even for an authorized subscriber.
            output.await_service = true;
            let request = if matches!(&event, PluginEvent::CommandCompleted {subscription,..} if subscription == "all")
            {
                Request::Subscribe {
                    id: "unexpected".into(),
                    filter: nanobug_plugin_sdk::commands::Filter::Completed {
                        command: "file.save".into(),
                        status: None,
                    },
                }
            } else {
                Request::Execute {
                    target: Target::Host {
                        id: "buffer.pin".into(),
                    },
                    arguments: json!({}),
                }
            };
            output.services.push(ServiceRequest {
                token: 16,
                operation: Service::Command { request },
            });
        }
        PluginEvent::Open
            if input.settings.get("publish").and_then(|v| v.as_bool()) == Some(true) =>
        {
            output.services.push(ServiceRequest {
                token: 3,
                operation: Service::Command {
                    request: registration("runtime", "F12"),
                },
            });
        }
        PluginEvent::Command { id, argument }
            if matches!(
                id.as_str(),
                "register" | "remove" | "replace" | "forge" | "erase"
            ) =>
        {
            output.await_service = true;
            let request = match id.as_str() {
                "remove" => Request::Unregister {
                    id: "runtime".into(),
                },
                "erase" => Request::Unregister {
                    id: "register".into(),
                },
                "forge" => registration("buffer.pin", "F12"),
                "replace" => registration("register", "F12"),
                _ => registration("runtime", argument["key"].as_str().unwrap_or("F12")),
            };
            output.services.push(ServiceRequest {
                token: 7,
                operation: Service::Command { request },
            });
        }
        PluginEvent::Command { id, argument } if id == "context" => {
            output.await_service = true;
            output.services.push(ServiceRequest {
                token: 12,
                operation: Service::Command {
                    request: Request::SetContext {
                        name: argument["name"].as_str().unwrap().to_owned(),
                        value: argument["value"].as_bool(),
                    },
                },
            });
        }
        PluginEvent::Command { id, argument } if id == "relay" || id == "forward" => {
            output.await_service = true;
            output.services.push(ServiceRequest {
                token: 11,
                operation: Service::Command {
                    request: Request::Execute {
                        target: serde_json::from_value(argument["destination"].clone()).unwrap(),
                        arguments: argument["args"].clone(),
                    },
                },
            });
        }
        PluginEvent::Command { id, argument } if id == "repository" => {
            output.services.push(ServiceRequest {
                token: 26,
                operation: Service::RunRepositoryTool {
                    root: argument["root"].as_str().unwrap().to_owned(),
                    tool: "fixture".into(),
                    args: vec!["/C:operation".into()],
                    stdin: r#"{"operation":""}"#.into(),
                    operation_id_field: "/operation".into(),
                },
            });
        }
        PluginEvent::Command { id, .. } if id == "pin" => {
            output.await_service = true;
            output.services.push(ServiceRequest {
                token: 7,
                operation: Service::Command {
                    request: Request::Execute {
                        target: Target::Host {
                            id: "buffer.pin".into(),
                        },
                        arguments: json!({}),
                    },
                },
            });
        }
        PluginEvent::ServiceResult { result } if result.token == 59 => {
            NOTICES.with(|v| v.borrow_mut().push(json!(result.value)));
        }
        PluginEvent::ServiceResult { result } => {
            output.service_value = Some(
                result
                    .value
                    .unwrap_or_else(|reason| json!({"failure":reason})),
            );
        }
        PluginEvent::Command { id, argument } => {
            output.service_value = Some(json!({"id": id, "argument": argument}));
        }
        _ => {}
    }
    output
}
