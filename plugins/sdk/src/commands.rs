//! Opt-in command metadata. The host owns identity, authorization, risk and target selection.
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const CONTRACT: &str = "commands-1";
pub const MAX_REQUEST_BYTES: usize = 64 * 1024;

/// A command is local to its owner unless explicitly exposed.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    #[default]
    Internal,
    User,
    Background,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Context {
    EditorNormal,
    EditorVisual,
    Explorer,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Unit,
    Bool,
    String,
    Integer,
    Unsigned,
    Number,
    Json,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub name: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(default)]
    pub optional: bool,
}

/// Shared by a manifest command's `api` table and a module's runtime registration.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Declaration {
    pub access: Access,
    /// Allow an authorized peer to call this command through the host.
    pub public: bool,
    pub aliases: Vec<String>,
    pub parameters: Vec<Parameter>,
    pub result: Kind,
}

/// A peer is selected by its canonical package name and ID, never by installation order.
#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "scope", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    Host {
        id: String,
    },
    Local {
        id: String,
    },
    Peer {
        name: String,
        plugin: String,
        id: String,
    },
}

/// Final states only. A queued invocation has no result yet.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Success,
    Failed,
    Cancelled,
    Unavailable,
    Denied,
}

/// An optional check may warn and let the write proceed. A veto prevents the write.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveDecision {
    Allow,
    Warn,
    Veto,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum Filter {
    Completed {
        command: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<Status>,
    },
    BeforeSave {
        order: i16,
        timeout_ms: u16,
    },
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// The supervisor supplies owner, module, project and instance.
    Register {
        id: String,
        title: String,
        #[serde(default)]
        key: Option<String>,
        #[serde(default)]
        contexts: std::collections::BTreeSet<Context>,
        #[serde(default)]
        api: Declaration,
    },
    /// Only dynamic declarations owned by the current live module may be removed.
    Unregister {
        id: String,
    },
    Execute {
        target: Target,
        arguments: Value,
    },
    /// Publish a local boolean for keymap conditions. None removes the fact.
    /// Its package, module, project and lifetime come exclusively from the host.
    SetContext {
        name: String,
        value: Option<bool>,
    },
    Subscribe {
        id: String,
        filter: Filter,
    },
    Unsubscribe {
        id: String,
    },
}

#[cfg(test)]
mod tests {
    use crate::ServiceRequest;
    use serde_json::json;

    #[test]
    fn notices_contain_status_but_no_private_result_and_a_save_response_is_explicit() {
        for event in [
            json!({"event":"command_completed","subscription":"pins","command":"buffer.pin","status":"success"}),
            json!({"event":"before_save","subscription":"guard"}),
        ] {
            let decoded = serde_json::from_value::<crate::PluginEvent>(event.clone()).unwrap();
            assert_eq!(serde_json::to_value(decoded).unwrap(), event);
        }
        for decision in ["allow", "warn", "veto"] {
            let output: crate::Output =
                serde_json::from_value(json!({"save_decision":decision})).unwrap();
            assert_eq!(
                serde_json::to_value(output).unwrap()["save_decision"],
                decision
            );
        }
        assert!(
            serde_json::from_value::<crate::Output>(json!({"save_decision":"approve_as_user"}))
                .is_err()
        );
    }

    #[test]
    fn subscriptions_describe_exact_filters_without_subscriber_identity_or_authority() {
        for filter in [
            json!({"event":"completed","command":"file.save","status":"failed"}),
            json!({"event":"before_save","order":-10,"timeout_ms":200}),
        ] {
            let request = json!({"kind":"subscribe","id":"gate","filter":filter});
            let decoded = serde_json::from_value::<super::Request>(request.clone()).unwrap();
            assert_eq!(serde_json::to_value(decoded).unwrap(), request);
            for field in ["namespace", "project", "grants", "veto", "source"] {
                let mut forged = request.clone();
                forged["filter"][field] = json!(true);
                assert!(serde_json::from_value::<super::Request>(forged).is_err());
            }
        }
        let unsubscribe = json!({"kind":"unsubscribe","id":"gate"});
        assert!(serde_json::from_value::<super::Request>(unsubscribe).is_ok());
    }

    #[test]
    fn context_updates_carry_only_a_local_name_and_an_optional_boolean() {
        for value in [json!(true), json!(false), json!(null)] {
            let request = json!({"kind":"set_context","name":"ready","value":value});
            let decoded = serde_json::from_value::<super::Request>(request.clone()).unwrap();
            assert_eq!(serde_json::to_value(decoded).unwrap(), request);
            for key in ["namespace", "module", "project", "origin", "generation"] {
                let mut forged = request.clone();
                forged[key] = json!("other");
                assert!(serde_json::from_value::<super::Request>(forged).is_err());
            }
        }
    }

    #[test]
    fn registration_is_local_to_the_invoking_module_and_has_no_implicit_public_access() {
        let request = json!({"token":1,"operation":{"service":"command","request":{
            "kind":"register","id":"inspect","title":"Inspect"
        }}});
        let decoded: ServiceRequest = serde_json::from_value(request.clone()).unwrap();
        let api = &serde_json::to_value(&decoded).unwrap()["operation"]["request"]["api"];
        assert_eq!(api["access"], "internal");
        assert_eq!(api["public"], false);
        for field in [
            "namespace",
            "module",
            "origin",
            "project",
            "risk",
            "permissions",
        ] {
            let mut forged = request.clone();
            forged["operation"]["request"][field] = json!("external");
            assert!(serde_json::from_value::<ServiceRequest>(forged).is_err());
        }
        let mut remove = request;
        remove["operation"]["request"] = json!({"kind":"unregister","id":"inspect"});
        assert!(serde_json::from_value::<ServiceRequest>(remove).is_ok());
    }

    #[test]
    fn guest_can_name_a_command_but_cannot_supply_identity_or_authority() {
        let request = json!({"token":4,"operation":{"service":"command","request":{
            "kind":"execute","target":{"scope":"host","id":"buffer.pin"},"arguments":{"pinned":true}
        }}});
        let decoded: ServiceRequest = serde_json::from_value(request.clone()).unwrap();
        assert_eq!(serde_json::to_value(&decoded).unwrap(), request);
        for field in [
            "origin",
            "project",
            "owner",
            "target_version",
            "grants",
            "confirmed",
            "generation",
        ] {
            for pointer in ["/operation/request", "/operation/request/target"] {
                let mut forged = request.clone();
                forged.pointer_mut(pointer).unwrap()[field] = json!("fake");
                assert!(serde_json::from_value::<ServiceRequest>(forged).is_err());
            }
        }
        assert!(!format!("{decoded:?}").contains("pinned"));
    }
}
