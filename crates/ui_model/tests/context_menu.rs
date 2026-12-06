use nanobug_ui_model::panel::Panel;
use serde_json::json;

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
    let menu=panel.context_menu.as_ref().unwrap();
    let argument=json!({"menu_instance":7,"menu_target":{"oid":"abc"},"menu_entry":"copy","menu_payload":{"oid":"abc"}});
    assert!(menu.validates_action("copy",&argument));
    let mut stale=argument.clone(); stale["menu_instance"]=8.into();
    assert!(!menu.validates_action("copy",&stale));
    stale=argument.clone(); stale["menu_target"]["oid"]="other".into();
    assert!(!menu.validates_action("copy",&stale));
    stale=argument; stale["menu_payload"]["oid"]="other".into();
    assert!(!menu.validates_action("copy",&stale));
    assert!(nanobug_ui_model::panel::accepts_contract(nanobug_ui_model::panel::CONTRACT,nanobug_ui_model::panel::METADATA_ACTIONS_CONTRACT));
    assert!(!nanobug_ui_model::panel::accepts_contract(nanobug_ui_model::panel::METADATA_ACTIONS_CONTRACT,nanobug_ui_model::panel::CONTRACT));
    let legacy:Panel=serde_json::from_value(json!({"id":"old","layout":{"type":"pane","id":"buttons"},
        "panes":[{"id":"buttons","title":"Actions","content":{"type":"buttons","items":[{"label":"Run(&R)","action":"run"}]}}],
        "menu":{"title":"Old menu","items":[{"label":"Run","action":"run"}]}})).unwrap();
    legacy.validate().unwrap();
    assert!(legacy.validated_action("@menu","run"));
    assert!(legacy.validated_action("buttons","run"));
}
