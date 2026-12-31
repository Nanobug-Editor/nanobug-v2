//! Propose one version-bound edit per open document on an explicit user command.
#![cfg(target_arch = "wasm32")]

use nanobug_plugin_sdk::{DocumentEdits, Edit, Input, Output, PluginEvent};

nanobug_plugin_sdk::export_plugin!(run);

fn run(input: Input) -> Output {
    if !matches!(input.event, PluginEvent::Command { id, .. } if id == "prefix") {
        return Output::default();
    }
    Output {
        document_edits: input
            .document
            .into_iter()
            .chain(input.open_documents)
            .map(|doc| DocumentEdits {
                opening: doc.opening,
                revision: doc.revision,
                edits: vec![Edit {
                    start: 0,
                    end: 0,
                    text: "prefix ".into(),
                }],
            })
            .collect(),
        ..Default::default()
    }
}
