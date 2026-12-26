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
    /// Formatter configuration. Directory and file paths are relative to the
    /// open project. First call has no file and null state.
    Formatter {
        directory: String,
        file: Option<FormatterFile>,
        state: Value,
    },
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
        text_nodes: Option<Box<[Declaration]>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        saved_nodes: Option<Box<[Declaration]>>,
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
pub struct FormatterFile {
    pub path: String,
    /// Missing files return None. Invalid, inaccessible or oversized files abort the request.
    pub text: Option<String>,
}

/// A bounded read, a declared option (None uses the original arguments), or failure.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum FormatterResolution {
    Read {
        path: String,
        #[serde(default)]
        state: Value,
    },
    Ready {
        choice: Option<String>,
    },
    Error {
        message: String,
    },
}

/// A diagnostic hook may return JSON null for no change, or an object with any of
/// these fields. Existing untyped guests use the same JSON representation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticResponse {
    /// None leaves the cache alone. Some(Null) clears it. Other values replace it.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub cache: Option<Value>,
    /// None keeps the supplemental diagnostic. Some(Null) clears it. Supply a
    /// diagnostic object to replace it, with ranges expressed in LSP UTF-16 positions.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub item: Option<Value>,
    /// Optional next request. Must be in the module's declared methods. At most
    /// four continuations share the initiating document version and deadline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Sent to the selected method, defaulting to null.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
    /// Returned unchanged with the next Diagnostic request, defaulting to null.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub state: Value,
}

// Serde invokes this function only for a present field, including explicit null.
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

impl DiagnosticResponse {
    pub fn follow_up(method: impl Into<String>, params: Value, state: Value) -> Self {
        Self {
            method: Some(method.into()),
            params,
            state,
            ..Default::default()
        }
    }
}

#[test]
fn diagnostic_declarations_preserve_wire_arrays_and_omitted_lists() {
    use serde_json::json;
    for extra in [
        json!({}),
        json!({"text_nodes": [], "saved_nodes": [["run", 1, 10, [4, 7]]]}),
        json!({"text_nodes": [["main", 0, 8, null]], "saved_nodes": []}),
    ] {
        let mut data =
            json!({"hook": "diagnostic", "uri": "file:///lib.rs", "state": null, "cache": {}});
        data.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let request: Request = serde_json::from_value(data.clone()).unwrap();
        assert_eq!(serde_json::to_value(request).unwrap(), data);
    }
}

#[test]
fn diagnostic_patches_preserve_absence_null_and_old_continuations() {
    use serde_json::json;
    for data in [
        json!({}),
        json!({"cache":null, "item":null}),
        json!({"cache":false, "item":{"message":"missing"}}),
        json!({"method":"example/next","params":{"at":0},"state":[1]}),
    ] {
        let response: DiagnosticResponse = serde_json::from_value(data.clone()).unwrap();
        assert_eq!(serde_json::to_value(response).unwrap(), data);
    }
}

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
