//! Shared SQL presentation, completion and formatting for the selected dialect.

#![cfg(target_arch = "wasm32")]

mod keywords;

use nanobug_plugin_sdk::{
    DocumentSnapshot, Edit, Input, Output, PluginEvent, Service, ServiceRequest, ServiceResult,
    export_plugin,
    language::{Completion, DocumentFeatures, HIGHLIGHT_QUERY_PREFIX, SyntaxQuery},
    sql,
};
use std::collections::BTreeSet;

/// Capture query shared by all dialects of the tree-sitter-sequel grammar.
const QUERY: &str = include_str!("../sql.scm");
/// Continuation token for the visible document features.
const PRESENT: u32 = 1;
/// Continuation token for diagnostics from the shared grammar.
const DIAGNOSE: u32 = 2;
/// Continuation token for the host formatter.
const FORMAT: u32 = 3;

export_plugin!(event);

/// Handle requests using the host's dialect for the readable input document.
fn event(input: Input) -> Output {
    let (Some(document), Some(dialect)) = (input.document, input.document_sql_dialect) else {
        return Output::default();
    };
    match input.event {
        PluginEvent::Open | PluginEvent::DocumentChanged => syntax(PRESENT, true),
        PluginEvent::Diagnose if dialect != sql::GENERIC => syntax(DIAGNOSE, false),
        PluginEvent::Complete { offset } => Output {
            completion_items: complete(&document.text, offset, &dialect),
            ..Output::default()
        },
        PluginEvent::Format {
            selection: None, ..
        } => wait(
            FORMAT,
            Service::FormatLanguage {
                tool: "sqlformat".into(),
            },
        ),
        PluginEvent::Format { .. } => format_error("This formatter works on the whole document."),
        PluginEvent::ServiceResult { result } => resume(&document, result),
        _ => Output::default(),
    }
}

/// Query SQL captures and optionally include highlighting for the `token` continuation.
fn syntax(token: u32, highlight: bool) -> Output {
    let query = if highlight {
        format!("{HIGHLIGHT_QUERY_PREFIX}{QUERY}")
    } else {
        QUERY.into()
    };
    wait(
        token,
        Service::QuerySyntax {
            language: "sql".into(),
            query,
        },
    )
}

/// Keep the original request open for the host's `operation` identified by `token`.
fn wait(token: u32, operation: Service) -> Output {
    Output {
        services: vec![ServiceRequest { token, operation }],
        await_service: true,
        ..Output::default()
    }
}

/// Convert a syntax or formatter `result` for the same `document` into editor output.
fn resume(document: &DocumentSnapshot, result: ServiceResult) -> Output {
    let value = match result.value {
        Ok(value) => value,
        Err(message) if result.token == FORMAT => return format_error(message),
        Err(message) => {
            return Output {
                message,
                ..Output::default()
            };
        }
    };
    if result.token == FORMAT {
        let serde_json::Value::String(text) = value else {
            return format_error("Invalid formatter response.");
        };
        return Output {
            edits: (text != document.text)
                .then(|| Edit {
                    start: 0,
                    end: document.text.len(),
                    text,
                })
                .into_iter()
                .collect(),
            ..Output::default()
        };
    }
    let Ok(mut parsed) = serde_json::from_value::<SyntaxQuery>(value) else {
        return Output::default();
    };
    if (parsed.opening, parsed.revision) != (document.opening, document.revision) {
        return Output::default();
    }
    match result.token {
        PRESENT => Output {
            document_features: Some(DocumentFeatures::from_captures(
                &document.text,
                parsed.captures,
            )),
            ..Output::default()
        },
        DIAGNOSE => {
            for diagnostic in &mut parsed.diagnostics {
                diagnostic.message.insert_str(0, "Shared SQL parser: ");
            }
            Output {
                diagnostics: parsed.diagnostics,
                ..Output::default()
            }
        }
        _ => Output::default(),
    }
}

/// Return a formatter `message` without an edit.
fn format_error(message: impl Into<String>) -> Output {
    Output {
        format_error: Some(message.into()),
        ..Output::default()
    }
}

/// Find completions for `dialect` at the UTF-8 byte `offset` in `text`.
fn complete(text: &str, offset: usize, dialect: &str) -> Vec<Completion> {
    let (Some(before), Some(after)) = (text.get(..offset), text.get(offset..)) else {
        return Vec::new();
    };
    let identifier = |ch| unicode_ident::is_xid_continue(ch) || ch == '$';
    let start = before
        .char_indices()
        .rev()
        .take_while(|&(_, ch)| identifier(ch))
        .last()
        .map_or(offset, |(index, _)| index);
    let end = offset
        + after
            .chars()
            .take_while(|&ch| identifier(ch))
            .map(char::len_utf8)
            .sum::<usize>();
    let prefix = &text[start..offset];
    let mut seen = BTreeSet::new();
    keywords::dialect(dialect)
        .iter()
        .chain(keywords::COMMON)
        .copied()
        .filter(|word| {
            word.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
                && *word != &text[start..end]
                && seen.insert(*word)
        })
        .take(64)
        .map(|word| Completion {
            label: word.into(),
            edit: Edit {
                start,
                end,
                text: word.into(),
            },
        })
        .collect()
}
