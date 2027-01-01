use nanobug_ui_model::panel::Panel;
use serde_json::json;

#[test]
fn menu_delivery_preserves_frozen_payload_and_keeps_host_input_strict() {
    let payload = json!({"path":"a", "pane":"business", "panel_revision":"opaque"});
    let menu: nanobug_ui_model::menu::ContextMenu = serde_json::from_value(json!({
        "id":7, "source":"list", "target":{"row":"a"},
        "anchor":{"type":"selection","row":"a"}, "on_close":"close",
        "tree":{"root":"actions","levels":{"actions":{"title":"Files","items":[
            {"id":"open","label":"Open","kind":{"kind":"action","action":"go","argument":payload}},
            {"id":"blocked","label":"Disabled","enabled":false,
             "kind":{"kind":"action","action":"go","argument":payload}}
        ]}}}
    }))
    .unwrap();
    menu.validate().unwrap();
    for (action, entry, data) in [("go", Some("open"), payload), ("close", None, json!(null))] {
        let shown = menu.action_argument(&data, entry);
        assert!(menu.validates_host_action(action, &shown));
        let mut received = shown.clone();
        received["pane"] = json!("@menu");
        received["panel_revision"] = json!(17);
        assert!(!menu.validates_host_action(action, &received));
        assert!(menu.validates_action(action, &received), "{received}");
        for name in ["pane", "panel_revision", "menu_source"] {
            let mut missing = received.clone();
            missing.as_object_mut().unwrap().remove(name);
            assert!(!menu.validates_action(action, &missing), "{missing}");
        }
        for (name, value) in [
            ("pane", json!("list")),
            ("pane", json!(42)),
            ("panel_revision", json!("17")),
            ("panel_revision", json!(-1)),
            ("panel_revision", json!(1.5)),
            ("extra", json!(true)),
            ("menu_source", json!("other")),
            ("menu_instance", json!(6)),
            ("menu_target", json!({"row":"b"})),
            ("menu_entry", json!("blocked")),
            ("menu_payload", json!({"path":"a"})),
            ("path", json!("b")),
        ] {
            let mut changed = received.clone();
            changed[name] = value;
            assert!(!menu.validates_action(action, &changed), "{changed}");
            assert!(!menu.validates_host_action(action, &changed), "{changed}");
        }
    }
}

/// A publisher declares a menu independently of the large document beneath it.
#[test]
fn context_menu_declares_bounded_actions_and_preserves_legacy_buttons() {
    let encoded = json!({
        "id":"fixture", "layout":{"type":"pane","id":"history"},
        "panes":[{"id":"history","title":"History", "content":{"type":"text","document":{"id":"doc","text":"large document"}}}],
        "context_menu":{
            "id":7,"source":"history","target":{"oid":"abc"},
            "anchor":{"type":"selection","row":"abc"}, "on_close":"close-menu",
            "tree":{"root":"root","levels":{"root":{"title":"Commit","items":[
                {"id":"copy","label":"Copy revision","kind":{"kind":"action","action":"copy","argument":{"oid":"abc"}}},
                {"id":"blocked","label":"Unavailable","enabled":false,"kind":{"kind":"action","action":"blocked"}}
            ]}}}
        }
    });
    let panel: Panel = serde_json::from_value(encoded).expect("current host accepts context menus");
    panel.validate().unwrap();
    assert!(panel.validated_action("@menu", "copy"));
    assert!(panel.validated_action("@menu", "close-menu"));
    assert!(!panel.validated_action("@menu", "blocked"));
    let menu = panel.context_menu.as_ref().unwrap();
    let argument = json!({"menu_instance":7,"menu_target":{"oid":"abc"},"menu_entry":"copy","menu_payload":{"oid":"abc"}});
    assert!(menu.validates_action("copy", &argument));
    assert!(!menu.validates_host_action("copy", &argument));
    let displayed = menu.action_argument(&json!({"oid":"abc"}), Some("copy"));
    assert!(menu.validates_host_action("copy", &displayed));
    let mut wrong_source = displayed;
    wrong_source["menu_source"] = "another".into();
    assert!(!menu.validates_host_action("copy", &wrong_source));
    let mut stale = argument.clone();
    stale["menu_instance"] = 8.into();
    assert!(!menu.validates_action("copy", &stale));
    stale = argument.clone();
    stale["menu_target"]["oid"] = "other".into();
    assert!(!menu.validates_action("copy", &stale));
    stale = argument;
    stale["menu_payload"]["oid"] = "other".into();
    assert!(!menu.validates_action("copy", &stale));
    assert!(nanobug_ui_model::panel::accepts_contract(
        nanobug_ui_model::panel::CONTRACT,
        nanobug_ui_model::panel::METADATA_ACTIONS_CONTRACT
    ));
    assert!(!nanobug_ui_model::panel::accepts_contract(
        nanobug_ui_model::panel::METADATA_ACTIONS_CONTRACT,
        nanobug_ui_model::panel::CONTRACT
    ));
    let legacy:Panel=serde_json::from_value(json!({"id":"old","layout":{"type":"pane","id":"buttons"},
        "panes":[{"id":"buttons","title":"Actions","content":{"type":"buttons","items":[{"label":"Run(&R)","action":"run"}]}}],
        "menu":{"title":"Old menu","items":[{"label":"Run","action":"run"}]}})).unwrap();
    legacy.validate().unwrap();
    assert!(legacy.validated_action("@menu", "run"));
    assert!(legacy.validated_action("buttons", "run"));
}
