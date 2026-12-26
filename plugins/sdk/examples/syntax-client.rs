//! A plugin asks the host for Markdown colors without needing a document or native tool permission.
#![cfg(target_arch = "wasm32")]

use nanobug_plugin_sdk::{
    DocumentSnapshot, Input, Output, PluginEvent, Service, ServiceRequest,
    syntax::{SyntaxRequest, SyntaxResponse, SyntaxStatus},
};
nanobug_plugin_sdk::export_plugin!(run);

fn run(input: Input) -> Output {
    match input.event {
        PluginEvent::Ui { .. } => request_colors(),
        // A caller may obtain source from another host service before asking for colors.
        PluginEvent::ServiceResult { result } if result.token == 0 => request_colors(),
        PluginEvent::ServiceResult { result } => {
            let response = result
                .value
                .ok()
                .and_then(|value| serde_json::from_value::<SyntaxResponse>(value).ok());
            let valid = response.is_some_and(|r| {
                r.status == SyntaxStatus::Ready
                    && r.opening == 17
                    && r.revision == 2
                    && r.provider.as_deref() == Some("builtin:markdown")
                    && r.highlights.iter().any(|s| s.range.start >= 600000)
            });
            Output {
                message: if valid {
                    "syntax-client-ok"
                } else {
                    "syntax-client-failed"
                }
                .into(),
                ..Default::default()
            }
        }
        _ => Output::default(),
    }
}

/// Source is owned by the caller; no file access or project execution is needed.
fn request_colors() -> Output {
    Output {
        await_service: true,
        services: vec![ServiceRequest {
            token: 1,
            operation: Service::HighlightSyntax {
                request: SyntaxRequest {
                    document: DocumentSnapshot {
                        path: None,
                        opening: 17,
                        revision: 2,
                        text: format!("{}\n# Heading 中文\n", "plain text\n".repeat(60000)),
                    },
                    filetype: Some("markdown".into()),
                },
            },
        }],
        ..Default::default()
    }
}
