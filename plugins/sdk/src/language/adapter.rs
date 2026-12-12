//! Language protocol extensions. Only the host sends requests to a server.
//! An adapter may select a declared method and transform payloads, never perform I/O.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Hook {
    Diagnostic,
    Pull,
    Result,
    Semantic,
    Status,
}

/// The serialized tag and payload are also the nb_adapt wire representation.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "hook", rename_all = "snake_case")]
pub enum Request {
    Status {
        method: String,
        params: Value,
    },
    Pull {
        uri: String,
    },
    Result {
        result: Value,
    },
    Semantic {
        text: String,
        legend: Value,
        data: Value,
    },
    Diagnostic {
        uri: String,
        state: Value,
        cache: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grammar: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name_field: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        saved: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text_nodes: Option<Vec<Declaration>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        saved_nodes: Option<Vec<Declaration>>,
    },
    Forward {
        params: Value,
    },
    Answer {
        id: u64,
        result: Value,
    },
}

pub type Declaration = (String, usize, usize, Option<[usize; 2]>);

#[derive(Debug, Serialize, Deserialize)]
pub struct Method {
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Relay {
    pub id: u64,
    #[serde(default)]
    pub params: Value,
}

#[test]
fn custom_status_and_relay_are_round_trip_contracts() {
    let status = Request::Status {
        method: "example/progress".into(),
        params: serde_json::json!({"stage":2}),
    };
    let data = serde_json::to_value(status).unwrap();
    assert_eq!(data["hook"], "status");
    assert!(matches!(
        serde_json::from_value::<Request>(data).unwrap(),
        Request::Status { .. }
    ));
    let denied: Relay = serde_json::from_str(r#"{"id":2}"#).unwrap();
    assert!(denied.params.is_null());
}
